use crate::ipc_common::*;

#[cfg(windows)]
#[test]
fn upload_invokes_enforce_window_capability_and_opaque_sources() {
    use mypikpak_desktop::{
        platform::{
            clock::MonotonicClock,
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        },
        wiring::{DesktopUploads, TransferAssembly},
    };
    use mypikpak_provider_fake::{
        drive::{DriveScenario, FakeDrive},
        transfers::{FakeUpload, UploadScenario},
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;
    use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let source = sandbox.path().join("test-source.bin");
        std::fs::write(&source, b"synthetic upload").unwrap();
        let upload = Arc::new(FakeUpload::new(
            FakeDrive::new_shared_tree(),
            UploadScenario::ReconcileConfirmed,
        ));
        let picks = Arc::new(AtomicUsize::new(0));
        let calls = picks.clone();
        let path = source.clone();
        let state = AppState::with_upload_services(
            "upload-ipc".into(),
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::new(DriveScenario::Normal)),
            TransferAssembly {
                remote: None,
                store: Some(Arc::new(
                    SqliteTransferStore::open(&sandbox.path().join("store.sqlite")).unwrap(),
                )),
                ledger: None,
                fs: Arc::new(DisabledFs),
                clock: Arc::new(MonotonicClock::new()),
                picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
                default_directory: None,
            },
            DesktopUploads {
                remote: upload.clone(),
                source_change: false,
                picker: Arc::new(move |_| {
                    calls.fetch_add(1, Relaxed);
                    let path = path.clone();
                    Box::pin(async move { Ok(vec![path]) })
                }),
            },
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let login = window(&app, "login");
        let third = window(&app, "third");
        let sid = invoke(&workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone();
        let picker = json!({"input":{"mode":"files","expectedSessionId":sid}});
        let enqueue_dummy = json!({"input":{"requestId":"batch","sourceGrantIds":["id"],
            "targetFolderId":null,"expectedSessionId":sid}});
        let reconcile_dummy = json!({"input":{"uploadId":"id","expectedSessionId":sid}});
        // TRF-DD02: the claim path shares the window, capability and session gates.
        let drop_dummy = json!({"input":{"dropId":"nope","expectedSessionId":sid}});
        let (disabled, _) = assemble(
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            true,
        );
        let disabled_window = window(&disabled, "workspace");
        let disabled_sid = invoke(&disabled_window, "session_get", json!({}))
            .await
            .unwrap()["sessionId"]
            .clone();
        for (cmd, input) in [
            ("transfer_pick_upload_sources", picker.clone()),
            ("transfer_take_dropped_sources", drop_dummy),
            ("transfer_enqueue_upload", enqueue_dummy),
            ("transfer_reconcile_upload", reconcile_dummy),
        ] {
            for window in [&login, &third] {
                let denied = invoke(window, cmd, input.clone()).await.unwrap_err();
                assert!(
                    denied.as_str().unwrap().contains("not allowed"),
                    "{cmd}: {denied}"
                );
            }
            let mut disabled_input = input.clone();
            disabled_input["input"]["expectedSessionId"] = disabled_sid.clone();
            assert_eq!(
                invoke(&disabled_window, cmd, disabled_input)
                    .await
                    .unwrap_err()["code"],
                "unsupported_capability"
            );
            let mut stale = input;
            stale["input"]["expectedSessionId"] = json!("stale");
            assert_eq!(
                invoke(&workspace, cmd, stale).await.unwrap_err()["code"],
                "session_changed"
            );
        }
        let direct = mypikpak_desktop::commands::transfers::transfer_pick_upload_sources(
            login,
            app.state(),
            mypikpak_desktop::ipc::dto::UploadPickInput {
                expected_session_id: sid.as_str().unwrap().to_owned(),
                mode: mypikpak_desktop::ipc::dto::UploadPickMode::Files,
            },
        )
        .await
        .err()
        .expect("login window is denied at the Rust entry");
        assert_eq!(direct.code, "permission_denied");
        assert_eq!(upload.counts(), (0, 0, 0, 0));
        assert_eq!(picks.load(Relaxed), 0);
        let picked = invoke(&workspace, "transfer_pick_upload_sources", picker)
            .await
            .unwrap();
        assert_eq!(picked["candidates"][0]["displayName"], "test-source.bin");
        assert_eq!(picked["candidates"][0]["scanning"], false);
        assert!(!picked.to_string().contains("sourcePath"));
        assert!(
            !picked
                .to_string()
                .contains(&source.display().to_string().replace('\\', "\\\\"))
        );
        assert!(!picked.to_string().contains("fingerprint"));
        let grant = &picked["candidates"][0]["sourceGrantId"];
        let input = json!({"input":{"requestId":"batch","sourceGrantIds":[grant,grant],
            "targetFolderId":null,"expectedSessionId":sid}});
        let admitted = invoke(&workspace, "transfer_enqueue_upload", input.clone())
            .await
            .unwrap();
        assert_eq!(admitted["acceptedCount"], 1);
        assert_eq!(
            invoke(&workspace, "transfer_enqueue_upload", input)
                .await
                .unwrap(),
            admitted
        );
        let id = &admitted["items"][0]["uploadId"];
        let snapshot = loop {
            let value = invoke(
                &workspace,
                "transfer_get_snapshot",
                json!({"input":{"expectedSessionId":sid}}),
            )
            .await
            .unwrap();
            if value["tasks"][0]["state"] == "failed" {
                break value;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!(snapshot["tasks"][0]["queueKind"], "upload");
        assert_eq!(snapshot["tasks"][0]["error"]["code"], "outcome_unknown");
        assert_eq!(snapshot["tasks"][0]["error"]["retry"], "reconcile");
        let result = invoke(
            &workspace,
            "transfer_reconcile_upload",
            json!({"input":{"uploadId":id,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(result["outcome"], "confirmed");
        assert_eq!(upload.counts(), (1, 0, 1, 1));
    });
}

#[cfg(windows)]
#[test]
fn lupui2_1_large_folder_pick_reports_scanning_or_live_count() {
    use mypikpak_desktop::{
        platform::{
            clock::MonotonicClock,
            pickers::{FakeDirectoryPicker, FakePick},
            transfer_fs::DisabledFs,
        },
        wiring::{DesktopUploads, TransferAssembly},
    };
    use mypikpak_provider_fake::{
        drive::{DriveScenario, FakeDrive},
        transfers::{FakeUpload, UploadScenario},
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;

    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let big = sandbox.path().join("big-album");
        std::fs::create_dir(&big).unwrap();
        let total_files = mypikpak_domain::limits::UPLOAD_JOB_CLASSIFY_FILES + 1;
        for index in 0..total_files {
            std::fs::write(big.join(format!("img-{index:04}.jpg")), b"x").unwrap();
        }
        let upload = Arc::new(FakeUpload::new(
            FakeDrive::new_shared_tree(),
            UploadScenario::ReconcileConfirmed,
        ));
        let folder = big.clone();
        let state = AppState::with_upload_services(
            "upload-ipc-large".into(),
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::new(DriveScenario::Normal)),
            TransferAssembly {
                remote: None,
                store: Some(Arc::new(
                    SqliteTransferStore::open(&sandbox.path().join("store.sqlite")).unwrap(),
                )),
                ledger: None,
                fs: Arc::new(DisabledFs),
                clock: Arc::new(MonotonicClock::new()),
                picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
                default_directory: None,
            },
            DesktopUploads {
                remote: upload,
                source_change: false,
                picker: Arc::new(move |_| {
                    let folder = folder.clone();
                    Box::pin(async move { Ok(vec![folder]) })
                }),
            },
        )
        .unwrap();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let sid = invoke(&workspace, "session_get", json!({})).await.unwrap()["sessionId"].clone();
        let picked = invoke(
            &workspace,
            "transfer_pick_upload_sources",
            json!({"input":{"mode":"folder","expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        let candidate = &picked["candidates"][0];
        assert_eq!(candidate["displayName"], "big-album");
        assert_eq!(candidate["kind"], "directory");
        assert!(candidate["scanning"].is_boolean());
        assert!(
            candidate["scanning"] == true || candidate["fileCount"] == total_files,
            "deferred candidate must report scanning=true or completed live count: {candidate}"
        );
    });
}
