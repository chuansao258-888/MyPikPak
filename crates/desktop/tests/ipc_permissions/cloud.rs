use crate::ipc_common::*;

#[test]
fn cloud_archive_commands_gate_on_window_capability_and_session() {
    scenario(async {
        let enabled_dir = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, archive) = app_in(
            enabled_dir.path(),
            Some(CloudScenario::Normal),
            Some(ArchiveScenario::ZipPlain),
        );
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let third = window(&app, "third");
        let sid = session(&workspace).await;
        for (command, body) in command_bodies(&sid) {
            for denied in [&login, &third] {
                acl_denied(
                    command,
                    invoke(denied, command, body.clone()).await.unwrap_err(),
                );
            }
            let mut stale = body;
            stale["input"]["expectedSessionId"] = json!("stale-session");
            assert_eq!(
                invoke(&workspace, command, stale).await.unwrap_err()["code"],
                "session_changed",
                "{command}"
            );
        }
        let direct = mypikpak_desktop::commands::cloud::cloud_list_tasks(
            login,
            app.state(),
            mypikpak_desktop::ipc::dto::CloudListInput {
                expected_session_id: sid.as_str().unwrap().to_owned(),
                cursor: None,
            },
        )
        .await
        .err()
        .expect("login window is denied at the Rust entry");
        assert_eq!(
            serde_json::to_value(direct).unwrap()["code"],
            "permission_denied"
        );
        assert_eq!(cloud.counters(), (0, 0, 0, 0, 0));
        assert_eq!(archive.counters(), (0, 0, 0));

        let disabled_dir = tempfile::tempdir().unwrap();
        let (disabled, _frames, disabled_cloud, disabled_archive) =
            app_in(disabled_dir.path(), None, None);
        let disabled_window = window(&disabled, "workspace");
        let disabled_sid = session(&disabled_window).await;
        for (command, mut body) in command_bodies(&disabled_sid) {
            body["input"]["expectedSessionId"] = disabled_sid.clone();
            assert_eq!(
                invoke(&disabled_window, command, body).await.unwrap_err()["code"],
                "unsupported_capability",
                "{command}"
            );
        }
        assert_eq!(disabled_cloud.counters(), (0, 0, 0, 0, 0));
        assert_eq!(disabled_archive.counters(), (0, 0, 0));
    });
}

#[test]
fn cloud_precheck_create_replay_reconcile_list_and_remove() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;

        let checks = invoke(
            &workspace,
            "cloud_precheck_links",
            json!({"input": {"expectedSessionId": sid, "lines": [
                {"index": 0, "text": "https://example.com/file.bin"},
                {"index": 1, "text": "magnet:?xt=urn:btih:secret-token"},
                {"index": 2, "text": "not a link"}
            ]}}),
        )
        .await
        .unwrap();
        let statuses: Vec<_> = checks
            .as_array()
            .unwrap()
            .iter()
            .map(|check| check["status"].clone())
            .collect();
        assert_eq!(
            statuses,
            [
                json!("valid_url"),
                json!("valid_magnet"),
                json!("invalid_format")
            ]
        );
        assert_eq!(checks[0]["displayHint"], "example.com");
        assert_eq!(checks[1]["displayHint"], "磁力链接");
        let text = checks.to_string();
        assert!(!text.contains("file.bin"));
        assert!(!text.contains("secret-token"));
        assert!(!text.contains("magnet:?"));

        let create = json!({"input": {"expectedSessionId": sid, "requestId": "req-cloud",
        "targetFolderId": null, "lines": [
            {"index": 0, "kind": "url",
             "text": "https://example.com/file.bin", "operationId": "op-url"},
            {"index": 1, "kind": "magnet",
             "text": "magnet:?xt=urn:btih:secret-token", "operationId": "op-magnet"}
        ]}});
        let admissions = invoke(&workspace, "cloud_create_tasks", create.clone())
            .await
            .unwrap();
        let admitted = admissions.as_array().unwrap();
        assert_eq!(admitted.len(), 2);
        assert_eq!(admitted[0]["index"], 0);
        assert_eq!(admitted[0]["operationId"], "op-url");
        assert_eq!(admitted[0]["outcome"], "confirmed");
        assert_eq!(admitted[0]["taskId"], "cloud-task-1");
        assert_eq!(admitted[1]["index"], 1);
        assert_eq!(admitted[1]["outcome"], "confirmed");
        assert_eq!(admitted[1]["taskId"], "cloud-task-2");
        let text = admissions.to_string();
        assert!(!text.contains("example.com"));
        assert!(!text.contains("urn:btih"));
        assert!(!text.contains("secret-token"));
        assert_eq!(cloud.counters().0, 2);

        let replayed = invoke(&workspace, "cloud_create_tasks", create.clone())
            .await
            .unwrap();
        assert_eq!(replayed, admissions);
        assert_eq!(cloud.counters().0, 2);
        let mut conflicting = create;
        conflicting["input"]["lines"][0]["text"] = json!("https://example.com/other.bin");
        assert_eq!(
            invoke(&workspace, "cloud_create_tasks", conflicting)
                .await
                .unwrap_err()["code"],
            "request_conflict"
        );
        assert_eq!(cloud.counters().0, 2);

        let reconciled = invoke(
            &workspace,
            "cloud_reconcile_submission",
            json!({"input": {"expectedSessionId": sid, "operationId": "op-url"}}),
        )
        .await
        .unwrap();
        assert_eq!(reconciled["outcome"], "confirmed");
        assert_eq!(reconciled["taskId"], "cloud-task-1");
        assert_eq!(cloud.counters().3, 0);

        let first = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        assert_eq!(first["tasks"].as_array().unwrap().len(), 3);
        assert_eq!(first["pending"], json!([]));
        let cursor = first["nextCursor"].as_str().unwrap().to_owned();
        let second = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid, "cursor": cursor}}),
        )
        .await
        .unwrap();
        assert_eq!(second["tasks"].as_array().unwrap().len(), 3);
        assert!(second["nextCursor"].is_null());
        let listing = first.to_string() + &second.to_string();
        assert!(!listing.contains("example.com") && !listing.contains("http"));

        let removed = invoke(
            &workspace,
            "cloud_remove_task",
            json!({"input": {"expectedSessionId": sid, "taskId": "cloud-task-1"}}),
        )
        .await
        .unwrap();
        assert_eq!(removed, json!({"removed": true}));
        assert_eq!(cloud.counters().4, 1);
        let after = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        let ids: Vec<_> = after["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["taskId"].clone())
            .collect();
        assert!(!ids.contains(&json!("cloud-task-1")));
    });
}

#[test]
fn cloud_lost_receipt_stays_unknown_until_reconcile() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::CreateLostReceipt), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        let admission = invoke(
            &workspace,
            "cloud_create_tasks",
            json!({"input": {"expectedSessionId": sid, "requestId": "req-lost",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "url",
                 "text": "https://example.com/lost.bin", "operationId": "op-lost"}
            ]}}),
        )
        .await
        .unwrap();
        assert_eq!(admission[0]["outcome"], "outcome_unknown");
        assert_eq!(admission[0]["errorCode"], "outcome_unknown");
        assert!(admission[0]["taskId"].is_null());

        let listing = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            listing["pending"],
            json!([{"operationId": "op-lost", "lineIndex": 0}])
        );
        assert_eq!(cloud.counters(), (1, 1, 0, 0, 0));

        let reconciled = invoke(
            &workspace,
            "cloud_reconcile_submission",
            json!({"input": {"expectedSessionId": sid, "operationId": "op-lost"}}),
        )
        .await
        .unwrap();
        assert_eq!(reconciled["outcome"], "confirmed");
        assert_eq!(reconciled["taskId"], "cloud-task-1");
        assert_eq!(cloud.counters(), (1, 1, 0, 1, 0));

        let listing = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        assert_eq!(listing["pending"], json!([]));
    });
}

#[test]
fn cloud_subscribe_streams_snapshot_frames() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, mut frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        invoke(
            &workspace,
            "cloud_subscribe",
            json!({"input": {"expectedSessionId": sid}, "onEvent": channel(90)}),
        )
        .await
        .unwrap();
        let (label, _, boot) = frame(&mut frames, 90).await;
        assert_eq!(label, "workspace");
        assert_eq!(boot["sessionId"], sid);
        let (label, _, first) = frame(&mut frames, 90).await;
        assert_eq!(label, "workspace");
        assert_eq!(first["sessionId"], sid);
        assert!(first["revision"].as_u64().unwrap() >= 1);
        assert_eq!(first["polling"], true);
        assert_eq!(first["unavailable"], false);
        let active: Vec<_> = first["active"]
            .as_array()
            .unwrap()
            .iter()
            .map(|task| task["taskId"].clone())
            .collect();
        assert_eq!(active, [json!("fixture-cloud-1"), json!("fixture-cloud-2")]);
        assert_eq!(first["completedCount"], 0);
        assert_eq!(first["failedCount"], 0);
        assert_eq!(first["totalBytes"], 1_572_864);
        assert!(!first.to_string().contains("http"));

        let polling = invoke(
            &workspace,
            "cloud_set_polling",
            json!({"input": {"expectedSessionId": sid, "enabled": false}}),
        )
        .await
        .unwrap();
        assert_eq!(polling, json!({"enabled": false}));
        let (_, _, second) = frame(&mut frames, 90).await;
        assert_eq!(second["polling"], false);
        assert!(second["revision"].as_u64().unwrap() > first["revision"].as_u64().unwrap());

        assert_eq!(
            invoke(
                &workspace,
                "cloud_subscribe",
                json!({"input": {"expectedSessionId": "stale"}, "onEvent": channel(91)}),
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(cloud.counters().1, 1);
    });
}

#[test]
fn cloud_subscribe_returns_with_first_frame_when_refresh_fails() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, mut frames, _cloud, _archive) = app_in(
            sandbox.path(),
            Some(CloudScenario::ListDuplicateToken),
            None,
        );
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            invoke(
                &workspace,
                "cloud_subscribe",
                json!({"input": {"expectedSessionId": sid}, "onEvent": channel(92)}),
            ),
        )
        .await
        .expect("cloud_subscribe must return without hanging when refresh fails")
        .unwrap();
        let (label, _, first) = frame(&mut frames, 92).await;
        assert_eq!(label, "workspace");
        assert_eq!(first["sessionId"], sid);
    });
}

/// BUB-2c: `cloud_remove_task` forwards the「同时删除云盘文件」choice.
#[test]
fn bub2c_remove_task_forwards_delete_files() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;

        invoke(
            &workspace,
            "cloud_remove_task",
            json!({"input": {"expectedSessionId": sid, "taskId": "fixture-cloud-1",
                "deleteFiles": true}}),
        )
        .await
        .unwrap();
        // Omitting the field keeps the record-only default.
        invoke(
            &workspace,
            "cloud_remove_task",
            json!({"input": {"expectedSessionId": sid, "taskId": "fixture-cloud-2"}}),
        )
        .await
        .unwrap();
        assert_eq!(
            cloud.remove_records(),
            vec![
                ("fixture-cloud-1".to_owned(), true),
                ("fixture-cloud-2".to_owned(), false),
            ]
        );
    });
}

/// BUB-2d: `cloud_clear_tasks` is workspace-gated and forwards scope + files.
#[test]
fn bub2d_clear_tasks_forwards_scope_and_delete_files() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let sid = session(&workspace).await;

        acl_denied(
            "cloud_clear_tasks",
            invoke(
                &login,
                "cloud_clear_tasks",
                json!({"input": {"expectedSessionId": sid, "scope": "completed",
                    "deleteFiles": true}}),
            )
            .await
            .unwrap_err(),
        );

        let cleared = invoke(
            &workspace,
            "cloud_clear_tasks",
            json!({"input": {"expectedSessionId": sid, "scope": "completed",
                "deleteFiles": true}}),
        )
        .await
        .unwrap();
        assert_eq!(cleared["cleared"].as_u64().unwrap(), 1);
        let records = cloud.clear_records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].0, vec!["PHASE_TYPE_COMPLETE".to_owned()]);
        assert!(records[0].1);

        invoke(
            &workspace,
            "cloud_clear_tasks",
            json!({"input": {"expectedSessionId": sid, "scope": "active"}}),
        )
        .await
        .unwrap();
        let records = cloud.clear_records();
        assert_eq!(
            records[1].0,
            vec![
                "PHASE_TYPE_PENDING".to_owned(),
                "PHASE_TYPE_RUNNING".to_owned(),
                "PHASE_TYPE_ERROR".to_owned(),
            ]
        );
        assert!(!records[1].1);
    });
}

/// CLIP-3b: a create reply's preview becomes a window-scoped thumb handle and
/// the provider's signed link never crosses IPC.
#[test]
fn clip3b_create_issues_preview_handle_without_leaking_the_link() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::CreatePreview), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        let admissions = invoke(
            &workspace,
            "cloud_create_tasks",
            json!({"input": {"expectedSessionId": sid, "requestId": "req-preview",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "magnet",
                 "text": "magnet:?xt=urn:btih:secret-token", "operationId": "op-preview"}
            ]}}),
        )
        .await
        .unwrap();
        let admitted = admissions.as_array().unwrap();
        assert_eq!(admitted.len(), 1);
        assert_eq!(admitted[0]["outcome"], "confirmed");
        assert_eq!(admitted[0]["fileName"], "cloud-magnet-1.bin");
        assert_eq!(admitted[0]["fileSize"], 1024);
        let preview = admitted[0]["thumbnailPreviewUrl"]
            .as_str()
            .expect("preview handle");
        assert!(
            preview.starts_with(&wiring::thumb_handle_url("")),
            "preview must be a local proxy url, got {preview}"
        );
        // The signed link, its host and its query never travel.
        let text = admissions.to_string();
        assert!(!text.contains("thumbnail.invalid"));
        assert!(!text.contains("sig=secret"));
        assert!(!text.contains("https://"));
        assert!(!text.contains("urn:btih"));
    });
}

/// CLD-LINK-R2 (user report 2026-12-15, `cloud.task.create invalid_input`):
/// an ed2k/thunder/ftp link detected on the clipboard and handed to the dialog
/// as a grant, and the same links pasted as text, are admitted end to end.
#[test]
fn cld_link_r2_clipboard_grant_and_text_links_create_tasks() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        let ed2k = "ed2k://|file|ABW-118.mp4|1073741824|0123456789ABCDEF0123456789ABCDEF|/";
        let links = [
            ed2k.to_owned(),
            "ftp://files.example.org/sample.bin".to_owned(),
            // thunder://AA<http url>ZZ, base64
            "thunder://QUFodHRwczovL2V4YW1wbGUuY29tL2EuYmluWlo=".to_owned(),
        ];
        for (index, link) in links.iter().enumerate() {
            // The focus detector is throttled, so only the first link takes the clipboard path.
            if index > 0 {
                let typed = invoke(
                    &workspace,
                    "cloud_create_tasks",
                    json!({"input": {"expectedSessionId": sid, "requestId": format!("req-text-{index}"),
                    "targetFolderId": null, "lines": [
                        {"index": 0, "kind": "url", "text": link, "operationId": format!("op-text-{index}")}
                    ]}}),
                )
                .await;
                assert!(typed.is_ok(), "text create for {link}: {typed:?}");
                continue;
            }
            let state = app.state::<mypikpak_desktop::wiring::AppState>();
            let owned = link.clone();
            state.set_clipboard_share_source(move || Some(owned.clone()));
            let hit = invoke(
                &workspace,
                "cloud_detect_clipboard_magnet",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap();
            let grant = hit["grantId"]
                .as_str()
                .unwrap_or_else(|| panic!("hit for {link}: {hit}"));
            let created = invoke(
                &workspace,
                "cloud_create_tasks",
                json!({"input": {"expectedSessionId": sid, "requestId": format!("req-grant-{index}"),
                "targetFolderId": null, "lines": [
                    {"index": 0, "kind": "url", "grantId": grant, "operationId": format!("op-grant-{index}")}
                ]}}),
            )
            .await;
            assert!(created.is_ok(), "grant create for {link}: {created:?}");
            let typed = invoke(
                &workspace,
                "cloud_create_tasks",
                json!({"input": {"expectedSessionId": sid, "requestId": format!("req-text-{index}"),
                "targetFolderId": null, "lines": [
                    {"index": 0, "kind": "url", "text": link, "operationId": format!("op-text-{index}")}
                ]}}),
            )
            .await;
            assert!(typed.is_ok(), "text create for {link}: {typed:?}");
        }
        assert_eq!(cloud.counters().0, 4);
    });
}

/// CLD-POP-4 (R-CLD4): the popup window label family is allowed exactly its
/// narrow command set — session read, capability snapshot, folder listing for
/// the save location, its payload, and task creation.
#[test]
fn cld_pop_popup_capability_allows_needed_commands() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let popup = window(&app, "clip-popup-0");
        let sid = session(&workspace).await;

        let projection = invoke(&popup, "session_get", json!({})).await.unwrap();
        assert!(projection["session"].is_object());
        invoke(&popup, "capability_get", json!({})).await.unwrap();
        invoke(
            &popup,
            "drive_list_folders",
            json!({"input": {"parentId": null, "expectedSessionId": sid}}),
        )
        .await
        .unwrap();

        let state = app.state::<mypikpak_desktop::wiring::AppState>();
        let ed2k = "ed2k://|file|ABW-118.mp4|1073741824|0123456789ABCDEF0123456789ABCDEF|/";
        assert_eq!(
            state.seed_clip_popup("clip-popup-0", sid.as_str().unwrap(), ed2k),
            1
        );
        let payload = invoke(&popup, "clip_popup_payload", json!({}))
            .await
            .unwrap();
        assert_eq!(payload["items"].as_array().unwrap().len(), 1);
        assert_eq!(payload["items"][0]["kind"], "ed2k");
    });
}

/// CLD-POP-4: the popup label gains no workspace command; the session control
/// commands (logout/subscribe) stay closed to it too.
#[test]
fn cld_pop_popup_capability_denies_workspace_commands() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let popup = window(&app, "clip-popup-0");
        for command in [
            "drive_list",
            "settings_get",
            "share_list",
            "trash_list",
            "transfer_get_snapshot",
            "cloud_read_clipboard_magnet",
            "session_logout",
        ] {
            acl_denied(
                command,
                invoke(&popup, command, json!({})).await.unwrap_err(),
            );
        }
        // The workspace command path is not relaxed for popup labels either.
        let login = window(&app, "login");
        acl_denied(
            "cloud_create_tasks",
            invoke(&login, "cloud_create_tasks", json!({}))
                .await
                .unwrap_err(),
        );
    });
}

/// LC-124 R6: a popup may no longer call `cloud_create_tasks`; it hands its
/// grants over to `workspace`, which receives reissued grants in FIFO order.
#[test]
fn cld_pop_popup_grant_create_succeeds() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let popup = window(&app, "clip-popup-0");
        let login = window(&app, "login");
        let sid = session(&workspace).await;
        let state = app.state::<mypikpak_desktop::wiring::AppState>();
        let ed2k = "ed2k://|file|ABW-118.mp4|1073741824|0123456789ABCDEF0123456789ABCDEF|/";
        state.seed_clip_popup("clip-popup-0", sid.as_str().unwrap(), ed2k);
        let payload = invoke(&popup, "clip_popup_payload", json!({}))
            .await
            .unwrap();
        let grant = payload["items"][0]["grantId"].as_str().unwrap().to_owned();

        // Popup cannot call cloud_create_tasks directly.
        acl_denied(
            "cloud_create_tasks",
            invoke(
                &popup,
                "cloud_create_tasks",
                json!({"input": {"expectedSessionId": sid, "requestId": "req-popup-0",
                "targetFolderId": null, "lines": [
                    {"index": 0, "kind": "url", "grantId": grant, "operationId": "op-popup-0"}
                ]}}),
            )
            .await
            .unwrap_err(),
        );

        // Workspace and login cannot call clip_popup_hand_over; popup cannot take orders.
        for wrong in [&workspace, &login] {
            acl_denied(
                "clip_popup_hand_over",
                invoke(
                    wrong,
                    "clip_popup_hand_over",
                    json!({"input": {
                        "expectedSessionId": sid,
                        "targetFolderId": null,
                        "targetFolderName": "全部文件"
                    }}),
                )
                .await
                .unwrap_err(),
            );
        }
        acl_denied(
            "clip_popup_take_save_orders",
            invoke(
                &popup,
                "clip_popup_take_save_orders",
                json!({"input": {"expectedSessionId": sid}}),
            )
            .await
            .unwrap_err(),
        );

        // Workspace cannot spend the popup-bound grant directly.
        let cross = invoke(
            &workspace,
            "cloud_create_tasks",
            json!({"input": {"expectedSessionId": sid, "requestId": "req-ws-0",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "url", "grantId": grant, "operationId": "op-ws-0"}
            ]}}),
        )
        .await
        .unwrap_err();
        assert_eq!(cross["code"], "invalid_input");

        // Hand over reissues the grant for workspace and queues it in order.
        let handed = invoke(
            &popup,
            "clip_popup_hand_over",
            json!({"input": {
                "expectedSessionId": sid,
                "targetFolderId": null,
                "targetFolderName": "全部文件"
            }}),
        )
        .await;
        assert!(handed.is_ok(), "hand_over: {handed:?}");
        let orders = invoke(
            &workspace,
            "clip_popup_take_save_orders",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        let orders = orders.as_array().unwrap();
        assert_eq!(orders.len(), 1);
        assert_eq!(orders[0]["kind"], "links");
        let ws_grant = orders[0]["items"][0]["grantId"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_ne!(ws_grant, grant);

        // Second take returns empty (never twice).
        let empty = invoke(
            &workspace,
            "clip_popup_take_save_orders",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        assert_eq!(empty.as_array().unwrap().len(), 0);

        // Workspace creates the task using the reissued grant.
        let created = invoke(
            &workspace,
            "cloud_create_tasks",
            json!({"input": {"expectedSessionId": sid, "requestId": "req-ws-1",
            "targetFolderId": null, "lines": [
                {"index": 0, "kind": "url", "grantId": ws_grant, "operationId": "op-ws-1"}
            ]}}),
        )
        .await;
        assert!(created.is_ok(), "ws create: {created:?}");
        assert_eq!(cloud.counters().0, 1);
    });
}

const PV_MAGNET: &str = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567";

#[derive(Default)]
struct CountingPreview {
    calls: std::sync::atomic::AtomicUsize,
}

impl mypikpak_core::cloud::LinkPreviewSource for CountingPreview {
    fn preview(
        &self,
        _link: &str,
    ) -> mypikpak_core::cloud::ports::CloudFuture<'_, Option<mypikpak_core::cloud::RawLinkPreview>>
    {
        self.calls
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Box::pin(async {
            Ok(Some(mypikpak_core::cloud::RawLinkPreview {
                name: "示例视频.mkv".into(),
                size_bytes: Some(1_048_576),
                file_count: Some(3),
                is_folder: true,
                cover: Some(mypikpak_core::cloud::PreviewCover {
                    mime: "image/png",
                    bytes: vec![0x89, b'P', b'N', b'G'].into(),
                }),
            }))
        })
    }
}

#[test]
fn cld_pv_preview_allowed_workspace() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        state.set_link_preview_source(Arc::new(CountingPreview::default()));
        let grant = state
            .cloud_grants
            .issue_magnet("workspace", &sid, PV_MAGNET.to_owned());
        let dto = invoke(
            &workspace,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": grant}}),
        )
        .await
        .unwrap();
        assert_eq!(dto["resourceStatus"], "ok");
        assert_eq!(dto["preview"]["name"], "示例视频.mkv");
        assert_eq!(dto["preview"]["size"], 1_048_576);
        assert_eq!(dto["preview"]["fileCount"], 3);
        assert_eq!(dto["preview"]["isFolder"], true);
        assert!(
            dto["preview"]["coverDataUrl"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        let text = dto.to_string();
        assert!(!text.contains("urn:btih"));
    });
}

#[test]
fn cld_pv_preview_allowed_clip_popup() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        state.set_link_preview_source(Arc::new(CountingPreview::default()));
        state.seed_clip_popup("clip-popup-1", &sid, PV_MAGNET);
        let popup = window(&app, "clip-popup-1");
        let payload = invoke(&popup, "clip_popup_payload", json!({}))
            .await
            .unwrap();
        let grant = payload["items"][0]["grantId"].as_str().unwrap().to_owned();
        let dto = invoke(
            &popup,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": grant}}),
        )
        .await
        .unwrap();
        assert_eq!(dto["resourceStatus"], "ok");
        assert_eq!(dto["preview"]["name"], "示例视频.mkv");
    });
}

#[test]
fn cld_pv_preview_foreign_window_grant_rejected() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        state.set_link_preview_source(Arc::new(CountingPreview::default()));
        state.seed_clip_popup("clip-popup-1", &sid, PV_MAGNET);
        let first = window(&app, "clip-popup-1");
        let payload = invoke(&first, "clip_popup_payload", json!({}))
            .await
            .unwrap();
        let grant = payload["items"][0]["grantId"].as_str().unwrap().to_owned();
        let second = window(&app, "clip-popup-2");
        let error = invoke(
            &second,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": grant}}),
        )
        .await
        .unwrap_err();
        assert_eq!(error["code"], "invalid_input");
    });
}

#[test]
fn cld_pv_preview_second_call_hits_cache() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        let source = Arc::new(CountingPreview::default());
        state.set_link_preview_source(source.clone());
        let grant = state
            .cloud_grants
            .issue_magnet("workspace", &sid, PV_MAGNET.to_owned());
        let body = json!({"input": {"expectedSessionId": sid, "grantId": grant}});
        let first = invoke(&workspace, "cloud_link_preview", body.clone())
            .await
            .unwrap();
        let second = invoke(&workspace, "cloud_link_preview", body)
            .await
            .unwrap();
        assert_eq!(first, second);
        assert_eq!(
            source.calls.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "a cached grant never re-requests the third-party preview"
        );
    });
}

/// PV-CR-3: the privacy switch is the AppState flag the settings consumer
/// writes; with it off the command sends no whatslink request at all.
#[test]
fn cld_pv_setting_off_never_calls_source() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        let source = Arc::new(CountingPreview::default());
        state.set_link_preview_source(source.clone());
        state.set_link_preview_enabled(false);
        let grant = state
            .cloud_grants
            .issue_magnet("workspace", &sid, PV_MAGNET.to_owned());
        let dto = invoke(
            &workspace,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": grant}}),
        )
        .await
        .unwrap();
        assert_eq!(dto["preview"], Value::Null);
        assert_eq!(
            source.calls.load(std::sync::atomic::Ordering::Relaxed),
            0,
            "the switch off sends no whatslink request"
        );
    });
}

/// PV-CR-7: the diag log never carries the raw link, its host or a visible
/// fragment — for a magnet grant, an https grant, and the invalid-grant error.
#[test]
fn cld_pv_diag_never_contains_link() {
    scenario(async {
        let dir = tempfile::tempdir().unwrap();
        mypikpak_desktop::platform::diag::init_file_logger(dir.path());
        let log_path = mypikpak_desktop::platform::diag::logs_dir()
            .expect("diag log dir")
            .join("mypikpak.log");
        let (app, _frames, _cloud, _archive) =
            app_in(dir.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        state.set_link_preview_source(Arc::new(CountingPreview::default()));

        let magnet =
            "magnet:?xt=urn:btih:c1d9b7a0c1d9b7a0c1d9b7a0c1d9b7a0c1d9b7a0&dn=cld-pv-diag-secret";
        let link = "https://cld-pv-diag.invalid/cld-pv-diag-secret.mp4";
        let magnet_grant = state
            .cloud_grants
            .issue_magnet("workspace", &sid, magnet.to_owned());
        invoke(
            &workspace,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": magnet_grant}}),
        )
        .await
        .unwrap();
        let link_grant = state.cloud_grants.issue_link(
            "workspace",
            &sid,
            mypikpak_domain::cloud::CloudTaskKind::Url,
            link.to_owned(),
        );
        invoke(
            &workspace,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": link_grant}}),
        )
        .await
        .unwrap();
        let error = invoke(
            &workspace,
            "cloud_link_preview",
            json!({"input": {"expectedSessionId": sid, "grantId": "cld-pv-diag-missing"}}),
        )
        .await
        .unwrap_err();
        assert_eq!(error["code"], "invalid_input");

        let log = std::fs::read_to_string(&log_path).expect("diag log file");
        // The command did write its own line here; only the link is absent.
        assert!(
            log.contains("link_preview outcome=ok"),
            "preview diag line missing"
        );
        for needle in ["cld-pv-diag", "c1d9b7a0", "urn:btih", "whatslink"] {
            assert!(!log.contains(needle), "diag leaked {needle}");
        }
    });
}

#[test]
fn lc36_torrent_grant_loads_valid_rejects_oversize_and_invalid() {
    use mypikpak_core::cloud::torrent::TORRENT_MAX_BYTES;
    use mypikpak_desktop::{ipc::error::IpcError, platform::pickers::load_torrent_grant_from_path};
    use mypikpak_domain::error::DomainError;

    let dir = tempfile::tempdir().unwrap();
    let valid_path = dir.path().join("sample.torrent");
    let valid_bytes =
        b"d8:announce1:x4:infod4:name1:a6:pieces20:\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0ee";
    std::fs::write(&valid_path, valid_bytes).unwrap();
    let (display_name, magnet) = load_torrent_grant_from_path(&valid_path).unwrap();
    assert_eq!(display_name, "sample.torrent");
    assert_eq!(
        magnet,
        "magnet:?xt=urn:btih:bbfe9239cd9852354f53a9d49d3fa92cf8f8beba"
    );

    let oversize_path = dir.path().join("huge.torrent");
    let file = std::fs::File::create(&oversize_path).unwrap();
    file.set_len((TORRENT_MAX_BYTES + 1) as u64).unwrap();
    let too_large = load_torrent_grant_from_path(&oversize_path).unwrap_err();
    assert_eq!(too_large, DomainError::TorrentTooLarge);
    let ipc_large = IpcError::cloud(too_large, "cloud.pick_torrent");
    assert_eq!(ipc_large.code, "torrent_too_large");
    assert_eq!(ipc_large.message_key, "cloud.torrent_too_large");

    let bad_path = dir.path().join("broken.torrent");
    std::fs::write(&bad_path, b"not-a-torrent").unwrap();
    let invalid = load_torrent_grant_from_path(&bad_path).unwrap_err();
    assert_eq!(invalid, DomainError::TorrentInvalid);
    let ipc_invalid = IpcError::cloud(invalid, "cloud.pick_torrent");
    assert_eq!(ipc_invalid.code, "torrent_invalid");
    assert_eq!(ipc_invalid.message_key, "cloud.torrent_invalid");

    let missing_path = dir.path().join("missing.torrent");
    assert_eq!(
        load_torrent_grant_from_path(&missing_path).unwrap_err(),
        DomainError::TorrentInvalid
    );
}

#[test]
fn lc36_torrent_grant_precheck_and_create_submits_magnet() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, cloud, _archive) =
            app_in(sandbox.path(), Some(CloudScenario::Normal), None);
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        let sid_str = sid.as_str().unwrap().to_owned();
        let state = app.state::<AppState>();
        let magnet = "magnet:?xt=urn:btih:bbfe9239cd9852354f53a9d49d3fa92cf8f8beba";
        let grant = state.issue_torrent_grant(
            "workspace",
            &sid_str,
            "sample.torrent".into(),
            magnet.into(),
        );

        let checks = invoke(
            &workspace,
            "cloud_precheck_links",
            json!({"input": {
                "expectedSessionId": sid,
                "lines": [],
                "torrents": [{"index": 0, "grantId": grant}]
            }}),
        )
        .await
        .unwrap();
        assert_eq!(checks[0]["status"], "torrent_path");
        assert_eq!(checks[0]["kind"], "torrent");
        assert_eq!(checks[0]["displayHint"], "sample.torrent");
        assert!(!checks.to_string().contains("magnet:?"));

        let admissions = invoke(
            &workspace,
            "cloud_create_tasks",
            json!({"input": {
                "expectedSessionId": sid,
                "requestId": "req-lc36",
                "targetFolderId": null,
                "lines": [{
                    "index": 0,
                    "kind": "torrent",
                    "grantId": grant,
                    "operationId": "op-lc36"
                }]
            }}),
        )
        .await
        .unwrap();
        assert_eq!(admissions[0]["outcome"], "confirmed");
        let task_id = admissions[0]["taskId"].as_str().unwrap();
        assert_eq!(cloud.counters().0, 1);

        let listing = invoke(
            &workspace,
            "cloud_list_tasks",
            json!({"input": {"expectedSessionId": sid}}),
        )
        .await
        .unwrap();
        let created = listing["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|task| task["taskId"] == task_id)
            .expect("created task in listing");
        assert_eq!(
            created["kind"], "magnet",
            "torrent grant must submit as magnet, never Torrent"
        );
    });
}
