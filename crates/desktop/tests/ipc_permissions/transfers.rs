use crate::ipc_common::*;

#[test]
fn destination_grants_expire_and_bind_window_and_session() {
    let clock = Arc::new(StepClock(AtomicU64::new(1_000)));
    let registry = DestinationRegistry::new(clock.clone());
    let grant = registry.issue(
        "workspace",
        "s1",
        std::path::PathBuf::from("C:\\Data\\Downloads"),
        "下载".into(),
    );
    assert!(!grant.contains("Downloads") && !grant.contains("C:"));
    assert_eq!(
        registry.resolve(&grant, "workspace", "s1").unwrap().label,
        "下载"
    );
    for (window, session) in [("login", "s1"), ("workspace", "s2")] {
        assert_eq!(
            registry.resolve(&grant, window, session).err(),
            Some(DomainError::DestinationUnavailable)
        );
    }
    assert!(registry.resolve("forged", "workspace", "s1").is_err());
    clock
        .0
        .store(1_000 + DESTINATION_GRANT_TTL_MS, Ordering::Relaxed);
    assert!(registry.resolve(&grant, "workspace", "s1").is_err());
}

#[test]
fn missing_store_maps_storage_failed_before_any_provider_call() {
    scenario(async {
        let clock: Arc<dyn Clock> = Arc::new(MonotonicClock::new());
        let fake = Arc::new(FakeTransfer::new(TransferScenario::Normal, clock.clone()));
        let app = mock_builder()
            .manage(
                AppState::with_transfers(
                    "transfer-storage-test".into(),
                    Some(Arc::new(FakeAuth::default())),
                    Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
                    true,
                    None,
                    disabled_assembly(clock, Some(fake.clone())),
                )
                .unwrap(),
            )
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let grant = app.state::<AppState>().issue_destination(
            "workspace",
            sid.as_str().unwrap(),
            std::path::PathBuf::from("C:\\unused"),
            "下载".into(),
        );
        assert_eq!(
            enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
                .await
                .unwrap_err(),
            json!({
                "code":"storage_failed","messageKey":"transfer.storage_failed",
                "retry":"manual","operationId":"transfer.enqueue_download"
            })
        );
        assert_eq!(
            invoke(
                &workspace,
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "storage_failed"
        );
        assert_eq!(fake.calls(), 0);
    });
}

#[test]
#[cfg(windows)]
fn transfer_commands_require_workspace_and_current_session() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (app, _frames, fake) =
            transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
        let login = window(&app, "login");
        let workspace = window(&app, "workspace");
        let viewer = window(&app, "viewer");
        let sid = session_id(&workspace).await;
        let control = json!({"input":{"transferIds":["t"],"expectedSessionId":sid}});
        let bodies = [
            (
                "transfer_pick_directory",
                json!({"input":{"expectedSessionId":sid,"pick":false}}),
            ),
            (
                "transfer_enqueue_download",
                json!({"input":{"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid,"requestId":"r"}}),
            ),
            (
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":sid}}),
            ),
            (
                "transfer_subscribe",
                json!({"input":{"expectedSessionId":sid},"onEvent":channel(80)}),
            ),
            ("transfer_pause", control.clone()),
            ("transfer_resume", control.clone()),
            ("transfer_retry", control.clone()),
            ("transfer_cancel", control.clone()),
            (
                "transfer_remove",
                json!({"input":{"transferIds":["t"],"deleteLocalFiles":false,"expectedSessionId":sid}}),
            ),
            (
                "transfer_reveal",
                json!({"input":{"transferId":"t","expectedSessionId":sid}}),
            ),
            (
                "transfer_upload_folder_files",
                json!({"input":{"expectedSessionId":sid,"jobId":"job","filter":"all","offset":0,"limit":10,"fresh":true}}),
            ),
        ];
        for origin in [&login, &viewer] {
            for (command, body) in &bodies {
                acl_denied(
                    command,
                    invoke(origin, command, body.clone()).await.unwrap_err(),
                );
            }
        }
        let dto = serde_json::from_value(json!({"expectedSessionId":sid})).unwrap();
        assert_eq!(
            mypikpak_desktop::commands::transfers::transfer_get_snapshot(
                viewer.clone(),
                app.state(),
                dto
            )
            .await
            .err()
            .unwrap()
            .code,
            "permission_denied"
        );
        let dto = serde_json::from_value(bodies[1].1["input"].clone()).unwrap();
        assert_eq!(
            mypikpak_desktop::commands::transfers::transfer_enqueue_download(
                login.clone(),
                app.state(),
                dto
            )
            .await
            .err()
            .unwrap()
            .code,
            "permission_denied"
        );
        assert_eq!(
            invoke(
                &workspace,
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":"not-committed"}})
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        assert_eq!(
            invoke(
                &workspace,
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":"  "}})
            )
            .await
            .unwrap_err()["code"],
            "invalid_input"
        );
        for input in [
            json!({"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid,"requestId":"r","unknown":true}),
            json!({"entryIds":["fixture-doc-1"],"destinationGrant":"g","expectedSessionId":sid}),
            json!({"entryIds":"fixture-doc-1","destinationGrant":"g","expectedSessionId":sid,"requestId":"r"}),
        ] {
            let rejected = invoke(
                &workspace,
                "transfer_enqueue_download",
                json!({"input":input}),
            )
            .await
            .unwrap_err();
            assert!(
                rejected
                    .as_str()
                    .unwrap()
                    .starts_with("invalid args `input` for command `transfer_enqueue_download`:"),
                "{rejected}"
            );
        }
        assert_eq!(fake.calls(), 0);
    });
}

#[test]
#[cfg(windows)]
fn picker_cancel_and_grant_binding_never_leak_paths() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let custom = temp.path().join("自定义目录");
        std::fs::create_dir_all(&custom).unwrap();
        let (app, _frames, fake) = transfer_app_in(
            temp.path(),
            TransferScenario::Normal,
            true,
            picker(vec![FakePick::Cancel, FakePick::Path(custom.clone())]),
        );
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let cancelled = invoke(
            &workspace,
            "transfer_pick_directory",
            json!({"input":{"expectedSessionId":sid,"pick":true}}),
        )
        .await
        .unwrap();
        assert_eq!(cancelled, json!({"cancelled":true}));
        assert_eq!(
            enqueue(&workspace, &sid, "req-forged", &["fixture-doc-1"], "forged")
                .await
                .unwrap_err(),
            json!({
                "code":"destination_unavailable","messageKey":"transfer.destination_unavailable",
                "retry":"manual","operationId":"transfer.enqueue_download"
            })
        );
        let picked = invoke(
            &workspace,
            "transfer_pick_directory",
            json!({"input":{"expectedSessionId":sid,"pick":false}}),
        )
        .await
        .unwrap();
        assert_eq!(picked["cancelled"], false);
        assert_eq!(picked["destination"]["destinationLabel"], "下载");
        assert_no_local_path(&picked, temp.path());
        let grant = picked["destination"]["destinationGrant"].as_str().unwrap();
        assert_eq!(
            enqueue(
                &workspace,
                &json!("other-session"),
                "req-1",
                &["fixture-doc-1"],
                grant
            )
            .await
            .unwrap_err()["code"],
            "destination_unavailable"
        );
        assert!(
            app.state::<AppState>()
                .resolve_destination(grant, "login", sid.as_str().unwrap())
                .is_err()
        );
        let picked_custom = invoke(
            &workspace,
            "transfer_pick_directory",
            json!({"input":{"expectedSessionId":sid,"pick":true}}),
        )
        .await
        .unwrap();
        assert_eq!(
            picked_custom["destination"]["destinationLabel"],
            "自定义目录"
        );
        assert_no_local_path(&picked_custom, temp.path());
        assert_eq!(fake.calls(), 0);
    });
}

#[test]
#[cfg(windows)]
fn lc106_the_command_answers_a_window_and_checks_its_input() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (app, _frames, _fake) =
            transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let input = |session: serde_json::Value, limit| {
            json!({"input": {
                "expectedSessionId": session, "jobId": "unknown", "filter": "all", "offset": 0, "limit": limit, "fresh": true
            }})
        };
        for limit in [0, 201] {
            assert_eq!(
                invoke(
                    &workspace,
                    "transfer_upload_folder_files",
                    input(sid.clone(), limit)
                )
                .await
                .unwrap_err()["code"],
                "invalid_input"
            );
        }
        assert_eq!(
            invoke(
                &workspace,
                "transfer_upload_folder_files",
                input(json!("other-session"), 10)
            )
            .await
            .unwrap_err()["code"],
            "session_changed"
        );
        let page = invoke(&workspace, "transfer_upload_folder_files", input(sid, 10))
            .await
            .unwrap();
        assert_eq!(page["items"], json!([]));
        assert_eq!(
            page["counts"],
            json!({"sending": 0, "waiting": 0, "done": 0, "failed": 0})
        );
        assert_eq!(page["sourceReadable"], true);
        assert_eq!(page["total"], 0);
    });
}
