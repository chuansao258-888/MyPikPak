use crate::ipc_common::*;

#[test]
fn trash_move_list_restore_purge_and_token_single_use() {
    scenario(async {
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            mypikpak_provider_fake::trash::TrashScenario::Normal,
        );
        let app = services_app(Some(drive), Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let moved = invoke(
            &workspace,
            "trash_move",
            json!({"input":{"entryIds":["fixture-doc-1"],"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            moved,
            json!({"results":[{"entryId":"fixture-doc-1","name":"拍摄清单.pdf","outcome":"succeeded"}]})
        );
        let page = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(page["discoveredTotalCount"], 8);
        assert_eq!(page["items"].as_array().unwrap().len(), 8);
        assert!(
            page["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "fixture-doc-1")
        );
        let ticket = invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"delete_selected","targetIds":["trash-doc-1"]},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(ticket["confirmationToken"], "token-1");
        assert_eq!(
            ticket["scope"],
            json!({"kind":"delete_selected","targetIds":["trash-doc-1"]})
        );
        let purged = invoke(
            &workspace,
            "trash_delete_permanently",
            json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(purged["results"][0]["outcome"], "succeeded");
        assert_eq!(purged["remainingTotalCount"], 7);
        for token in ["token-1", "forged"] {
            assert_eq!(
                invoke(
                    &workspace,
                    "trash_delete_permanently",
                    json!({"input":{"confirmationToken":token,"expectedSessionId":sid}}),
                )
                .await
                .unwrap_err(),
                json!({"code":"confirmation_invalidated","messageKey":"trash.confirmation_invalidated","retry":"none","operationId":"trash.entry.purge"})
            );
        }
        assert_eq!(
            invoke(
                &workspace,
                "trash_delete_permanently",
                json!({"input":{"confirmationToken":" ","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        assert_eq!(
            invoke(
                &workspace,
                "trash_empty",
                json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "confirmation_invalidated"
        );
        let after = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(after["discoveredTotalCount"], 7);
        // Restore in place brings the entry back into the drive tree.
        let restored = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["fixture-doc-1"],"expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(restored["status"], "restored");
        assert_eq!(restored["targetLabel"], "全部文件");
        assert_eq!(restored["results"][0]["outcome"], "succeeded");
        assert!(trash.calls() > 0);
    });
}

#[test]
fn trash_empty_all_covers_two_pages_and_scope_change_invalidates() {
    scenario(async {
        use mypikpak_provider_fake::trash::TrashScenario;
        let (_, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashTwoPagesSeven,
        );
        let app = services_app(None, Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let first = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(first["items"].as_array().unwrap().len(), 4);
        assert_eq!(first["discoveredTotalCount"], 7);
        let cursor = first["nextCursor"].clone();
        assert!(cursor.as_str().unwrap().contains(':'));
        let second = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid,"cursor":cursor}}),
        )
        .await
        .unwrap();
        assert_eq!(second["items"].as_array().unwrap().len(), 3);
        assert_eq!(second["nextCursor"], Value::Null);
        assert_eq!(second["discoveredTotalCount"], 7);
        let ticket = invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"empty_all"},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            ticket["scope"],
            json!({"kind":"empty_all","discoveredTotalCount":7,"scopeEpoch":0})
        );
        let emptied = invoke(
            &workspace,
            "trash_empty",
            json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(emptied["deletedTotalCount"], 7);
        assert!(emptied["newScopeEpoch"].as_u64().unwrap() >= 1);
        let after = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(after["items"].as_array().unwrap().len(), 0);
        assert_eq!(after["nextCursor"], Value::Null);

        let (_, scope_change) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashScopeMutatesDuringConfirm,
        );
        let app = services_app(None, Some(scope_change.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        invoke(
            &workspace,
            "trash_issue_confirmation",
            json!({"input":{"scope":{"kind":"empty_all"},"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "trash_empty",
                json!({"input":{"confirmationToken":"token-1","expectedSessionId":sid}}),
            )
            .await
            .unwrap_err()["code"],
            "confirmation_invalidated"
        );
        let still = invoke(
            &workspace,
            "trash_list",
            json!({"input":{"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(still["discoveredTotalCount"], 8);
    });
}

#[test]
fn trash_restore_original_parent_missing_then_targeted() {
    scenario(async {
        use mypikpak_provider_fake::trash::TrashScenario;
        let (drive, trash) = shared_fakes(
            mypikpak_provider_fake::drive::DriveScenario::Normal,
            TrashScenario::TrashRestoreParentMissing,
        );
        let app = services_app(Some(drive), Some(trash.clone()));
        let workspace = window(&app, "workspace");
        let sid = drive_session(&workspace).await;
        let missing = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["trash-video-1"],"expectedSessionId":sid,"requestId":"r1"}}),
        )
        .await
        .unwrap();
        assert_eq!(missing["status"], "original_parent_missing");
        assert_eq!(missing["missingEntryIds"], json!(["trash-video-1"]));
        assert_eq!(missing["originalPathLabel"], "全部文件/旅行照片");
        let restored = invoke(
            &workspace,
            "trash_restore",
            json!({"input":{"entryIds":["trash-video-1"],"targetFolderId":"fixture-folder-deep","expectedSessionId":sid,"requestId":"r2"}}),
        )
        .await
        .unwrap();
        assert_eq!(restored["status"], "restored");
        assert_eq!(restored["targetLabel"], "2026 夏季归档");
        assert_eq!(restored["results"][0]["outcome"], "succeeded");
    });
}
