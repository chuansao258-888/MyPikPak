use crate::ipc_common::*;

#[test]
fn write_and_trash_commands_require_workspace_acl_and_capability() {
    scenario(async {
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(drive.clone()), Some(trash.clone()));
        let login = window(&app, "login");
        let viewer = window(&app, "viewer");
        for origin in [&login, &viewer] {
            for cmd in [
                "drive_create_folder",
                "drive_rename",
                "drive_set_starred",
                "drive_list_folders",
                "drive_move",
                "drive_copy",
                "drive_reconcile_mutation",
                "trash_move",
                "trash_list",
                "trash_restore",
                "trash_issue_confirmation",
                "trash_delete_permanently",
                "trash_empty",
                "trash_reconcile_mutation",
            ] {
                acl_denied(cmd, invoke(origin, cmd, json!({})).await.unwrap_err());
            }
        }
        assert_eq!(drive.calls(), 0);
        assert_eq!(trash.calls(), 0);
        let dto = serde_json::from_value(json!({
            "parentId": null, "name": "x", "expectedSessionId": "s", "requestId": "r"
        }))
        .unwrap();
        assert_eq!(
            mypikpak_desktop::commands::drive::drive_create_folder(login.clone(), app.state(), dto)
                .await
                .err()
                .unwrap()
                .code,
            "permission_denied"
        );
        let disabled = services_app(None, None);
        let workspace = window(&disabled, "workspace");
        let sid = drive_session(&workspace).await;
        for (cmd, body) in [
            (
                "drive_create_folder",
                json!({"parentId":null,"name":"x","expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_rename",
                json!({"entryId":"fixture-doc-1","newName":"x","expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_set_starred",
                json!({"entryIds":["a"],"starred":true,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_list_folders",
                json!({"parentId":null,"expectedSessionId":sid}),
            ),
            (
                "drive_move",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "drive_copy",
                json!({"entryIds":["a"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "trash_move",
                json!({"entryIds":["a"],"expectedSessionId":sid,"requestId":"r"}),
            ),
            ("trash_list", json!({"expectedSessionId":sid})),
            (
                "trash_restore",
                json!({"entryIds":["a"],"expectedSessionId":sid,"requestId":"r"}),
            ),
            (
                "trash_issue_confirmation",
                json!({"scope":{"kind":"empty_all"},"expectedSessionId":sid}),
            ),
            (
                "trash_delete_permanently",
                json!({"confirmationToken":"t","expectedSessionId":sid}),
            ),
            (
                "trash_empty",
                json!({"confirmationToken":"t","expectedSessionId":sid}),
            ),
        ] {
            assert_eq!(
                invoke(&workspace, cmd, json!({"input":body}))
                    .await
                    .unwrap_err()["code"],
                "unsupported_capability",
                "{cmd}"
            );
        }
        for (cmd, operation) in [
            ("drive_reconcile_mutation", "drive.reconcile_mutation"),
            ("trash_reconcile_mutation", "trash.reconcile_mutation"),
        ] {
            assert_eq!(
                invoke(
                    &workspace,
                    cmd,
                    json!({"input":{"mutationReceiptId":format!("{sid}:999"),"expectedSessionId":sid}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"operation_not_found","messageKey":"drive.operation_not_found","retry":"none","operationId":operation})
            );
        }
        assert_eq!(drive.calls(), 0);
        assert_eq!(trash.calls(), 0);
    });
}

#[test]
fn drive_create_folder_conflict_suggestion_and_name_validation() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let conflict = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"旅行照片","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            conflict,
            json!({"status":"name_conflict","suggestedName":"旅行照片(1)"})
        );
        for name in ["  ", "..", "a/b", "a\\b", "a\u{7}b"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_create_folder",
                    json!({"input":{"parentId":null,"name":name,"expectedSessionId":sid,"requestId":"r1"}}),
                )
                .await
                .unwrap_err()["code"],
                "invalid_input",
                "{name:?}"
            );
        }
        assert_eq!(fake.calls(), 1);
        let missing = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap_err();
        assert!(
            missing
                .as_str()
                .unwrap()
                .starts_with("invalid args `input`"),
            "{missing}"
        );
        let unknown = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"x","expectedSessionId":sid,"requestId":"r1","extra":1}}),
        )
        .await
        .unwrap_err();
        assert!(
            unknown
                .as_str()
                .unwrap()
                .starts_with("invalid args `input`"),
            "{unknown}"
        );
        let created = invoke(
            &workspace,
            "drive_create_folder",
            json!({"input":{"parentId":null,"name":"新目录","expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(created["status"], "created");
        assert_eq!(created["entry"]["name"], "新目录");
        assert_eq!(created["entry"]["kind"], "folder");
        assert_eq!(fake.calls(), 2);
        let listing = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert!(
            listing["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == created["entry"]["id"])
        );
    });
}

#[test]
fn drive_rename_star_and_request_replay_by_request_id() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let renamed = invoke(
            &workspace,
            "drive_rename",
            json!({"input":{"entryId":"fixture-doc-1","newName":"重命名.pdf","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(renamed["status"], "renamed");
        assert_eq!(renamed["entry"]["name"], "重命名.pdf");
        let calls = fake.calls();
        let replay = invoke(
            &workspace,
            "drive_rename",
            json!({"input":{"entryId":"fixture-doc-1","newName":"重命名.pdf","expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(replay, renamed);
        assert_eq!(fake.calls(), calls);
        assert_eq!(
            invoke(
                &workspace,
                "drive_rename",
                json!({"input":{"entryId":"fixture-doc-1","newName":"别的名字.pdf","expectedSessionId":sid,"requestId":"r1"}}),
            )
            .await
            .unwrap_err()["code"],
            "request_conflict"
        );
        assert_eq!(
            invoke(
                &workspace,
                "drive_rename",
                json!({"input":{"entryId":"missing","newName":"x.pdf","expectedSessionId":sid,"requestId":"r3"}}),
            )
            .await
            .unwrap_err(),
            json!({"code":"drive_not_found","messageKey":"drive.not_found","retry":"none","operationId":"drive.entry.rename"})
        );
        let starred = invoke(
            &workspace,
            "drive_set_starred",
            json!({"input":{"entryIds":["fixture-doc-1","fixture-image-1"],"starred":true,"expectedSessionId":sid,"requestId":"r4"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            starred,
            json!({"results":[
                {"entryId":"fixture-doc-1","name":"重命名.pdf","outcome":"succeeded"},
                {"entryId":"fixture-image-1","name":"海岸日出.jpg","outcome":"succeeded"}
            ]})
        );
        let detail = invoke(
            &workspace,
            "drive_get",
            json!({"input":{"entryId":"fixture-doc-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(detail["starred"], true);
    });
}

#[test]
fn drive_list_folders_move_fences_and_batch_partial_failures() {
    scenario(async {
        use mypikpak_provider_fake::drive::DriveScenario;
        let (normal, _) = shared_fakes(
            DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(normal.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let folders = invoke(
            &workspace,
            "drive_list_folders",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let names: Vec<_> = folders["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "2026 夏季归档",
                "异常测试目录",
                "旅行照片",
                "空归档夹",
                "重复游标测试"
            ]
        );
        assert!(
            folders["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["kind"] == "folder")
        );
        assert_eq!(folders["nextCursor"], Value::Null);
        for target in ["fixture-folder-travel", "travel-folder-sub"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_move",
                    json!({"input":{"entryIds":["fixture-folder-travel"],"targetFolderId":target,"expectedSessionId":sid,"requestId":"m1"}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"invalid_input","messageKey":"drive.move_into_subtree","retry":"none","operationId":"drive.entry.move"})
            );
        }
        // LIB-B44: the list, one light read of the folder and the ancestors of the target.
        assert_eq!(normal.calls(), 3);
        // Copying into the current parent numbers the duplicate instead of overwriting.
        let copied = invoke(
            &workspace,
            "drive_copy",
            json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":null,"expectedSessionId":sid,"requestId":"c1"}}),
        )
        .await
        .unwrap();
        assert_eq!(copied["targetLabel"], "全部文件");
        assert_eq!(copied["results"][0]["outcome"], "succeeded");
        assert_eq!(copied["results"][0]["finalName"], "拍摄清单(1).pdf");
        let (partial, _) = shared_fakes(
            DriveScenario::WritePartialFail,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(partial), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let moved = invoke(
            &workspace,
            "drive_move",
            json!({"input":{"entryIds":["fixture-doc-1","fixture-image-1"],"targetFolderId":"fixture-folder-travel","expectedSessionId":sid,"requestId":"m1"}}),
        )
        .await
        .unwrap();
        assert_eq!(moved["targetLabel"], "旅行照片");
        assert_eq!(moved["results"][0]["outcome"], "succeeded");
        assert_eq!(moved["results"][0].get("finalName"), None);
        assert_eq!(moved["results"][1]["outcome"], "failed");
        assert_eq!(moved["results"][1]["code"], "network_failed");
        assert_eq!(moved["results"][1].get("operationId"), None);
    });
}

#[test]
fn drive_write_timeout_unknown_carries_receipt_and_reconciles() {
    scenario(async {
        use mypikpak_provider_fake::drive::{DriveScenario, FakeDrive};
        let fake = Arc::new(FakeDrive::new(DriveScenario::WriteTimeoutUnknown));
        let app = services_app(Some(fake.clone()), None);
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let input = json!({"input":{"entryIds":["fixture-doc-1"],"targetFolderId":"fixture-folder-travel","expectedSessionId":sid,"requestId":"m1"}});
        let first = invoke(&workspace, "drive_move", input.clone())
            .await
            .unwrap_err();
        assert_eq!(first["code"], "outcome_unknown");
        assert_eq!(first["messageKey"], "drive.mutation_unknown");
        assert_eq!(first["retry"], "reconcile");
        let receipt = first["operationId"].as_str().unwrap();
        assert!(receipt.contains(':'));
        let calls = fake.calls();
        assert_eq!(
            invoke(&workspace, "drive_move", input).await.unwrap_err(),
            first
        );
        assert_eq!(fake.calls(), calls);
        let resolved = invoke(
            &workspace,
            "drive_reconcile_mutation",
            json!({"input":{"mutationReceiptId":receipt,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(resolved["status"], "resolved");
        assert_eq!(resolved["results"][0]["outcome"], "succeeded");
        assert_eq!(
            invoke(
                &workspace,
                "drive_reconcile_mutation",
                json!({"input":{"mutationReceiptId":"missing:0","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "operation_not_found"
        );
        let listing = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert!(
            listing["items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|item| item["id"] != "fixture-doc-1")
        );
    });
}
