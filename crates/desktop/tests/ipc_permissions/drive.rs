use crate::ipc_common::*;

#[test]
fn drive_invoke_requires_workspace_explicit_nullable_parent_and_current_scope() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let fake = Arc::new(FakeDrive::default());
        let app = drive_app(Some(fake.clone()));
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let input = json!({"input":{"parentId":null,"expectedSessionId":"not-committed"}});
        assert_eq!(
            invoke(&workspace, "drive_list", input.clone())
                .await
                .unwrap_err()["code"],
            "session_changed"
        );
        for origin in [&login, &viewer] {
            for cmd in ["drive_list", "drive_get"] {
                acl_denied(cmd, invoke(origin, cmd, input.clone()).await.unwrap_err());
            }
            let dto = serde_json::from_value(input["input"].clone()).unwrap();
            let error =
                mypikpak_desktop::commands::drive::drive_list(origin.clone(), app.state(), dto)
                    .await
                    .err()
                    .unwrap();
            assert_eq!(error.code, "permission_denied");
            let dto = serde_json::from_value(json!({"entryId":"item","expectedSessionId":"old"}))
                .unwrap();
            assert_eq!(
                mypikpak_desktop::commands::drive::drive_get(origin.clone(), app.state(), dto)
                    .await
                    .err()
                    .unwrap()
                    .code,
                "permission_denied"
            );
        }
        let sid = drive_session(&workspace).await;
        for input in [
            json!({"expectedSessionId":sid}),
            json!({"parentId":null,"expectedSessionId":sid,"unknown":true}),
            json!({"parentId":null,"expectedSessionId":sid,"filterCategory":"garbage"}),
            json!({"parentId":[],"expectedSessionId":sid}),
        ] {
            let rejected = invoke(&workspace, "drive_list", json!({"input":input}))
                .await
                .unwrap_err();
            assert!(
                rejected
                    .as_str()
                    .unwrap()
                    .starts_with("invalid args `input` for command `drive_list`:"),
                "{rejected}"
            );
        }
        assert_eq!(
            invoke(
                &workspace,
                "drive_list",
                json!({"input":{"parentId":null,"cursor":"forged","expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        assert_eq!(fake.calls(), 0);
        let first = invoke(
            &workspace,
            "drive_list",
            json!({"input":{"parentId":null,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 8);
        let cursor = &first["nextCursor"];
        assert!(cursor.as_str().unwrap().contains(':'));
        let next = invoke(&workspace, "drive_list", json!({"input":{
            "parentId":null,"expectedSessionId":sid,"cursor":cursor,
            "sortField": null, "sortDirection": "desc", "foldersFirst": true, "filterCategory":"all"
        }})).await.unwrap();
        assert_eq!(next["nextCursor"], Value::Null);
        let detail = invoke(
            &workspace,
            "drive_get",
            json!({"input":{"entryId":"travel-img-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            detail["locationPath"],
            json!([{"id":null,"name":"全部文件"},{"id":"fixture-folder-travel","name":"旅行照片"}])
        );
        assert!(detail["sizeBytes"].is_u64());
        assert_eq!(fake.calls(), 3);
        let disabled = drive_app(None);
        let window_disabled = window(&disabled, "workspace");
        let sid = drive_session(&window_disabled).await;
        assert_eq!(
            invoke(
                &window_disabled,
                "drive_list",
                json!({"input":{"parentId":null,"expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "unsupported_capability"
        );
    });
}

#[test]
fn drive_errors_use_operation_context() {
    scenario(async {
        use mypikpak_provider_fake::drive::{DriveScenario, FakeDrive};
        for (scene, key) in [
            (DriveScenario::RootFailOnce, "drive.load_failed"),
            (DriveScenario::AppendFailOnce, "drive.append_failed"),
            (DriveScenario::DetailsFailOnce, "drive.details_failed"),
        ] {
            let app = drive_app(Some(Arc::new(FakeDrive::new(scene))));
            let workspace = window(&app, "workspace");
            let sid = drive_session(&workspace).await;
            let first = json!({"input":{"parentId":null,"expectedSessionId":sid}});
            let (cmd, input, op) = match scene {
                DriveScenario::AppendFailOnce => {
                    let page = invoke(&workspace, "drive_list", first).await.unwrap();
                    (
                        "drive_list",
                        json!({"input":{"parentId":null,"expectedSessionId":sid,"cursor":page["nextCursor"]}}),
                        "drive.list.children",
                    )
                }
                DriveScenario::DetailsFailOnce => (
                    "drive_get",
                    json!({"input":{"entryId":"fixture-doc-1","expectedSessionId":sid}}),
                    "drive.item.get",
                ),
                _ => ("drive_list", first, "drive.list.children"),
            };
            assert_eq!(
                invoke(&workspace, cmd, input.clone()).await.unwrap_err(),
                json!({"code":"network_failed","messageKey":key,"retry":"manual","operationId":op})
            );
            assert!(invoke(&workspace, cmd, input).await.is_ok());
            let error = invoke(
                &workspace,
                "drive_get",
                json!({"input":{"entryId":"fixture-b-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err();
            assert_eq!(error["code"], "drive_not_found");
            assert!(error.get("locationPath").is_none());
        }
    });
}

#[test]
fn drive_dto_safe_integer_limits_apply_to_size_and_each_statistic() {
    use mypikpak_desktop::ipc::dto::{DriveEntryDetailDto, DriveEntryDto};
    use mypikpak_domain::drive::{
        DriveEntry, DriveEntryDetail, EntryCategory, EntryId, EntryKind, FolderStats,
    };
    const MAX: u64 = 9_007_199_254_740_991;
    let entry = |size| DriveEntry {
        width: None,
        height: None,
        id: EntryId("synthetic".into()),
        name: "test".into(),
        kind: EntryKind::File,
        category: EntryCategory::Other,
        size_bytes: Some(size),
        content_hash: None,
        modified_at: None,
        created_at: None,
        starred: false,
    };
    let dto = DriveEntryDto::try_from(entry(MAX)).unwrap();
    assert_eq!(serde_json::to_value(dto).unwrap()["sizeBytes"], MAX);
    assert_eq!(
        DriveEntryDto::try_from(entry(MAX + 1)).err(),
        Some(DomainError::DriveInvalidResponse)
    );
    for (folders, files, size) in [
        (MAX, MAX, MAX),
        (MAX + 1, 0, 0),
        (0, MAX + 1, 0),
        (0, 0, MAX + 1),
    ] {
        let dto = DriveEntryDetailDto::try_from(DriveEntryDetail {
            entry: entry(0),
            location_path: vec![],
            created_at: None,
            folder_stats: Some(FolderStats {
                folder_count: folders,
                file_count: files,
                total_size_bytes: size,
                partial: false,
            }),
            add_source: None,
            source_link: None,
        });
        if folders == MAX {
            assert_eq!(
                serde_json::to_value(dto.unwrap()).unwrap()["folderStats"],
                json!({"folderCount":MAX,"fileCount":MAX,"totalSizeBytes":MAX,"partial":false})
            );
        } else {
            assert_eq!(dto.err(), Some(DomainError::DriveInvalidResponse));
        }
    }
}

#[test]
fn drive_display_commands_enforce_workspace_acl_session_and_validation() {
    scenario(async {
        use mypikpak_provider_fake::drive::FakeDrive;
        let app = drive_app(Some(Arc::new(FakeDrive::default())));
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");

        let list_input = json!({"input":{"expectedSessionId":"not-committed"}});
        let set_input = json!({"input":{
            "expectedSessionId":"not-committed",
            "folderKey":"folder:root",
            "sortField":"name",
            "sortDirection":"asc"
        }});

        assert_eq!(
            invoke(&workspace, "drive_display_list", list_input.clone())
                .await
                .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(&workspace, "drive_display_set", set_input.clone())
                .await
                .unwrap_err()["code"],
            "session_changed"
        );

        for origin in [&login, &viewer] {
            acl_denied(
                "drive_display_list",
                invoke(origin, "drive_display_list", list_input.clone())
                    .await
                    .unwrap_err(),
            );
            acl_denied(
                "drive_display_set",
                invoke(origin, "drive_display_set", set_input.clone())
                    .await
                    .unwrap_err(),
            );
        }

        let sid = drive_session(&workspace).await;
        for bad_key in ["", "folder:", "unknown:key"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "drive_display_set",
                    json!({"input":{
                        "expectedSessionId": sid,
                        "folderKey": bad_key,
                        "sortField": "name"
                    }})
                )
                .await
                .unwrap_err()["code"],
                "invalid_input"
            );
        }

        let saved = invoke(
            &workspace,
            "drive_display_set",
            json!({"input":{
                "expectedSessionId": sid,
                "folderKey": "folder:a",
                "sortField": "name",
                "sortDirection": "asc",
                "pinFoldersTop": false,
                "viewType": "list"
            }}),
        )
        .await
        .unwrap();
        assert_eq!(saved["folderKey"], "folder:a");
        assert_eq!(saved["sortField"], "name");
        assert_eq!(saved["sortDirection"], "asc");
        assert_eq!(saved["pinFoldersTop"], false);
        assert_eq!(saved["viewType"], "list");

        let listed = invoke(
            &workspace,
            "drive_display_list",
            json!({"input":{"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        assert_eq!(listed["entries"].as_array().unwrap().len(), 1);
        assert_eq!(listed["entries"][0]["folderKey"], "folder:a");
    });
}
