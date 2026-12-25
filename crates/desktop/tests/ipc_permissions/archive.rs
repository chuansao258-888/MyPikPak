use crate::ipc_common::*;

#[test]
fn archive_listing_filters_hostile_paths_and_extract_reconciles() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let (app, _frames, _cloud, archive) = app_in(
            sandbox.path(),
            Some(CloudScenario::Normal),
            Some(ArchiveScenario::ZipPlain),
        );
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;

        let mut collected = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut body = json!({"input": {
                "expectedSessionId": sid, "archiveFileId": "fixture-archive-1"
            }});
            if let Some(value) = &cursor {
                body["input"]["cursor"] = json!(value);
            }
            let page = invoke(&workspace, "archive_list_entries", body)
                .await
                .unwrap();
            assert_eq!(page["archiveName"], "归档包.zip");
            assert_eq!(page["encrypted"], false);
            assert_eq!(page["passwordRequired"], false);
            for entry in page["entries"].as_array().unwrap() {
                let path = entry["path"].as_str().unwrap();
                assert!(!path.contains(".."), "{path}");
                assert!(!path.starts_with('/'), "{path}");
                assert!(!path.contains(':'), "{path}");
                assert!(!path.contains('\\'), "{path}");
                collected.push(path.to_owned());
            }
            match page["nextCursor"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => break,
            }
        }
        assert_eq!(
            collected,
            [
                "docs",
                "readme.txt",
                "image-1.jpg",
                "video-1.mp4",
                "notes.md"
            ]
        );

        let docs = invoke(
            &workspace,
            "archive_list_entries",
            json!({"input": {"expectedSessionId": sid,
                "archiveFileId": "fixture-archive-1", "innerPath": "docs"}}),
        )
        .await
        .unwrap();
        let paths: Vec<_> = docs["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(paths, ["docs/guide.pdf", "docs/sub"]);
        assert!(docs["nextCursor"].is_null());

        let required = invoke(
            &workspace,
            "archive_list_entries",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-2"}}),
        )
        .await
        .unwrap_err();
        assert_eq!(required["code"], "archive_password_required");
        let wrong = invoke(
            &workspace,
            "archive_list_entries",
            json!({"input": {"expectedSessionId": sid,
                "archiveFileId": "fixture-archive-2", "password": "wrong-guess"}}),
        )
        .await
        .unwrap_err();
        assert_eq!(wrong["code"], "archive_password_incorrect");
        assert!(!wrong.to_string().contains("wrong-guess"));
        let opened = invoke(
            &workspace,
            "archive_list_entries",
            json!({"input": {"expectedSessionId": sid,
                "archiveFileId": "fixture-archive-2", "password": "synthetic-pass"}}),
        )
        .await
        .unwrap();
        assert_eq!(opened["encrypted"], true);
        assert_eq!(opened["passwordRequired"], true);
        assert_eq!(opened["entries"][0]["path"], "secret.txt");
        assert!(!opened.to_string().contains("synthetic-pass"));

        let issue = invoke(
            &workspace,
            "archive_issue_operation_id",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["readme.txt", "docs"]}}),
        )
        .await
        .unwrap();
        let operation = issue["operationId"].as_str().unwrap().to_owned();
        assert!(operation.starts_with("extract-"));
        let start = json!({"input": {"expectedSessionId": sid, "operationId": operation,
            "archiveFileId": "fixture-archive-1",
            "targetFolderId": "fixture-folder-target",
            "selectedPaths": ["readme.txt", "docs"]}});
        let started = invoke(&workspace, "archive_start_extract", start.clone())
            .await
            .unwrap();
        assert_eq!(started["state"], "extracting");
        assert!(started["extractId"].is_string());
        assert_eq!(archive.counters().1, 1);
        let again = invoke(&workspace, "archive_start_extract", start)
            .await
            .unwrap();
        assert_eq!(again, started);
        assert_eq!(archive.counters().1, 1);

        let status_body = json!({"input": {"expectedSessionId": sid,
            "operationId": operation}});
        let first_status = invoke(&workspace, "archive_get_status", status_body.clone())
            .await
            .unwrap();
        assert_eq!(first_status["state"], "extracting");
        assert_eq!(first_status["totalCount"], 2);
        assert!(first_status["resultFolderId"].is_null());
        let second_status = invoke(&workspace, "archive_get_status", status_body)
            .await
            .unwrap();
        assert_eq!(second_status["state"], "completed");
        assert_eq!(second_status["completedCount"], 2);
        assert_eq!(
            second_status["resultFolderId"],
            json!(format!("extract-folder-{operation}"))
        );
        assert_eq!(archive.counters().2, 2);
        assert!(!second_status.to_string().contains("synthetic-pass"));

        let hostile = invoke(
            &workspace,
            "archive_issue_operation_id",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["../escape.bin"]}}),
        )
        .await
        .unwrap_err();
        assert_eq!(hostile["code"], "invalid_input");
        let mismatch = invoke(
            &workspace,
            "archive_start_extract",
            json!({"input": {"expectedSessionId": sid, "operationId": operation,
                "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["notes.md"]}}),
        )
        .await
        .unwrap_err();
        assert_eq!(mismatch["code"], "request_conflict");
        assert_eq!(archive.counters().1, 1);
    });
}

#[test]
fn tar_cold_start_uses_runtime_database_and_original_operation_without_resubmission() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let data_dir = sandbox.path().canonicalize().unwrap();
        // This is the debug runtime override consumed by wiring::setup.
        // The headless desktop harness uses the same absolute directory
        // and runtime filename, while app_in above deliberately retains
        // its own store.sqlite fixture filename.
        unsafe { std::env::set_var("MYPIKPAK_FAKE_DATA_DIR", &data_dir) };
        let runtime_database = data_dir.join("mypikpak.sqlite3");
        let operation_id = OperationId("tar-cold-start-operation".into());
        let seeded = SqliteTransferStore::open(&runtime_database).unwrap();
        assert_eq!(
            seeded
                .issue_operation(&Submission {
                    account: "synthetic-a".into(),
                    operation_id: operation_id.clone(),
                    kind: OperationKind::Cloud,
                    request_id: "tar-cold-start-request".into(),
                    key: "tar:pack".into(),
                    digest: "tar:fixed-cold-start".into(),
                    status: SubmissionStatus::Pending,
                    attempts: 0,
                    remote_ids: vec![],
                    extract_id: None,
                    created_at: 1,
                    updated_at: 1,
                })
                .unwrap(),
            IssueOutcome::Inserted
        );
        drop(seeded);

        let cloud = Arc::new(FakeCloud::new(CloudScenario::Normal));
        cloud.seed_tar_status(TarTaskSnapshot {
            operation_id: operation_id.clone(),
            state: TarTaskState::Pending,
            file_name: Some("cold-start.tar".into()),
            origin_label: Some("恢复目录".into()),
            error_code: None,
        });

        // Construct, drop, and construct a second desktop host against
        // the same debug runtime directory to model an executable restart.
        let first = restarted_desktop_app(&data_dir, cloud.clone());
        drop(first);
        let restarted = restarted_desktop_app(&data_dir, cloud.clone());
        let workspace = window(&restarted, "workspace");
        let sid = session(&workspace).await;
        let status = invoke(
            &workspace,
            "cloud_get_tar_status",
            json!({"input": {"expectedSessionId": sid, "operationId": operation_id.0}}),
        )
        .await
        .unwrap();
        assert_eq!(status["operationId"], "tar-cold-start-operation");
        assert_eq!(status["state"], "running");
        let (creates, _lists, status_reads, _reconciles, _removes) = cloud.counters();
        assert_eq!(
            status_reads, 1,
            "the first post-restart read is one status call"
        );
        assert_eq!(creates, 0, "cold start must not submit a tar again");

        let reopened = SqliteTransferStore::open(&runtime_database).unwrap();
        assert!(
            reopened
                .get_operation("synthetic-a", &operation_id)
                .unwrap()
                .is_some()
        );
        assert_eq!(
            reopened
                .list_unresolved("synthetic-a", OperationKind::Cloud)
                .unwrap()
                .into_iter()
                .filter(|row| row.key == "tar:pack")
                .count(),
            1,
            "the restart must not add ledger rows"
        );
        unsafe { std::env::remove_var("MYPIKPAK_FAKE_DATA_DIR") };
    });
}

#[test]
fn lc30_completed_extraction_refreshes_archive_folder_via_drive_change() {
    scenario(async {
        let sandbox = tempfile::tempdir().unwrap();
        let store =
            Arc::new(SqliteTransferStore::open(&sandbox.path().join("store.sqlite")).unwrap());
        let tree = FakeDrive::new_shared_tree();
        let mut search_assembly = SearchAssembly::new(None, Some(store.clone()), None);
        search_assembly.source = Some(Arc::new(
            mypikpak_provider_fake::search::FakeSearchSource::for_drive_tree(
                &tree.lock().unwrap(),
                search_assembly.clock.clone(),
            ),
        ));
        let drive = Arc::new(FakeDrive::with_tree(tree.clone(), DriveScenario::Normal));
        let server_drive = FakeDrive::with_tree(tree, DriveScenario::Normal);
        let fake_archive = Arc::new(FakeArchive::new(ArchiveScenario::ZipPlain));
        let state = AppState::with_cloud_services(
            "lc30-archive-refresh".into(),
            Arc::new(FakeAuth::default()),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            drive.clone(),
            TransferAssembly {
                remote: None,
                store: Some(store.clone()),
                ledger: Some(store),
                fs: Arc::new(DisabledFs),
                clock: Arc::new(MonotonicClock::new()),
                picker: Arc::new(FakeDirectoryPicker::new(FakePick::Cancel)),
                default_directory: None,
            },
            None,
            Some(fake_archive.clone() as Arc<dyn ArchiveRemote>),
            search_assembly,
        )
        .unwrap();
        let mut changes = state.search.subscribe_drive_changes();
        let search = state.search.clone();
        let app = mock_builder()
            .manage(state)
            .invoke_handler(export::builder().invoke_handler())
            .build(tauri::generate_context!())
            .unwrap();
        let workspace = window(&app, "workspace");
        let sid = session(&workspace).await;
        let sid_str = sid.as_str().unwrap();

        let mut active = false;
        for _ in 0..400 {
            if search.status(sid_str).unwrap().phase
                == mypikpak_domain::search::SearchIndexPhase::Active
            {
                active = true;
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(active, "search index did not become active");
        while changes.try_recv().is_ok() {}

        let issue = invoke(
            &workspace,
            "archive_issue_operation_id",
            json!({"input": {"expectedSessionId": sid, "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["readme.txt"]}}),
        )
        .await
        .unwrap();
        let operation = issue["operationId"].as_str().unwrap().to_owned();
        invoke(
            &workspace,
            "archive_start_extract",
            json!({"input": {"expectedSessionId": sid, "operationId": operation,
                "archiveFileId": "fixture-archive-1",
                "targetFolderId": "fixture-folder-target",
                "selectedPaths": ["readme.txt"]}}),
        )
        .await
        .unwrap();

        let status_body = json!({"input": {"expectedSessionId": sid, "operationId": operation}});
        let first = invoke(&workspace, "archive_get_status", status_body.clone())
            .await
            .unwrap();
        assert_eq!(first["state"], "extracting");
        // Simulate the server creating the extracted folder next to the archive.
        mypikpak_core::drive::DriveRemote::create_folder(
            &server_drive,
            &"synthetic-a".into(),
            None,
            "extracted-folder",
        )
        .await
        .unwrap();
        let second = invoke(&workspace, "archive_get_status", status_body)
            .await
            .unwrap();
        assert_eq!(second["state"], "completed");

        let change = tokio::time::timeout(std::time::Duration::from_secs(3), changes.recv())
            .await
            .expect("expected DriveChange after completed extraction")
            .unwrap();
        assert!(change.parents.iter().any(Option::is_none), "{change:?}");
    });
}
