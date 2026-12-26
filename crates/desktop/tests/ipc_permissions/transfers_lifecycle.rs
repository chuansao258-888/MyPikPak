use crate::ipc_common::*;

#[test]
#[cfg(windows)]
fn enqueue_replay_channel_frames_and_file_lifecycle() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let revealer = Arc::new(RecordingRevealer::default());
        let (app, mut frames, fake) = transfer_app_in_with_revealer(
            temp.path(),
            TransferScenario::Normal,
            true,
            picker(vec![]),
            revealer.clone(),
        );
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        invoke(
            &workspace,
            "transfer_subscribe",
            json!({"input":{"expectedSessionId":sid},"onEvent":channel(81)}),
        )
        .await
        .unwrap();
        let (label, index, first) = frame(&mut frames, 81).await;
        assert_eq!((label.as_str(), index), ("workspace", 0));
        assert_eq!(first["kind"], "snapshot");
        assert_eq!(first["sessionId"], sid);
        assert_eq!(first["tasks"], json!([]));
        assert_eq!(
            first["revision"],
            snapshot(&workspace, &sid).await["revision"]
        );
        let grant = default_grant(&workspace, &sid).await;
        let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
            .await
            .unwrap();
        let ids = accepted["acceptedTransferIds"].as_array().unwrap().clone();
        assert_eq!(ids.len(), 1);
        let id = ids[0].as_str().unwrap().to_owned();
        assert_eq!(accepted["partialFailures"], json!([]));
        assert_eq!(accepted["snapshot"]["tasks"].as_array().unwrap().len(), 1);
        let task = &accepted["snapshot"]["tasks"][0];
        assert_eq!(task["name"], "拍摄清单.pdf");
        assert_eq!(task["category"], "doc");
        assert_eq!(task["totalBytes"], 100_000);
        assert_eq!(task["destinationLabel"], "下载");
        assert!(task["state"] == "queued" || task["state"] == "running");
        assert_no_local_path(&accepted, temp.path());
        assert!(!accepted.to_string().contains("fake-token"));
        let completed = wait_task(&workspace, &sid, &id, "completed").await;
        let calls_before_replay = fake.calls();
        let replayed = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
            .await
            .unwrap();
        assert_eq!(replayed["acceptedTransferIds"], json!(ids));
        assert_eq!(replayed["snapshot"]["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(fake.calls(), calls_before_replay);
        let other = temp.path().join("别处");
        std::fs::create_dir_all(&other).unwrap();
        let other_grant = app.state::<AppState>().issue_destination(
            "workspace",
            sid.as_str().unwrap(),
            other,
            "别处".into(),
        );
        assert_eq!(
            enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &other_grant)
                .await
                .unwrap_err(),
            json!({
                "code":"request_conflict","messageKey":"ipc.request_conflict",
                "retry":"none","operationId":"transfer.enqueue_download"
            })
        );
        assert_eq!(completed["transferredBytes"], 100_000);
        assert_eq!(completed["canDeleteLocalFile"], true);
        assert!(completed["completedAt"].as_str().unwrap().ends_with('Z'));
        assert!(completed.get("error").is_none());
        let file = temp.path().join("downloads").join("拍摄清单.pdf");
        assert_eq!(std::fs::metadata(&file).unwrap().len(), 100_000);
        let mut events = drain(&mut frames, 81);
        let saw_completed = |events: &[Value]| {
            events.iter().any(|event| {
                event["kind"] == "delta"
                    && event["update"]["type"] == "task"
                    && event["update"]["task"]["transferId"] == id.as_str()
                    && event["update"]["task"]["state"] == "completed"
            })
        };
        for _ in 0..100 {
            if saw_completed(&events) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            events.extend(drain(&mut frames, 81));
        }
        let mut last_revision = first["revision"].as_u64().unwrap();
        for event in &events {
            assert_eq!(event["sessionId"], sid);
            if event["kind"] == "delta" {
                let revision = event["revision"].as_u64().unwrap();
                assert!(revision > last_revision, "{event}");
                last_revision = revision;
            }
        }
        assert!(saw_completed(&events), "{events:?}");
        assert_eq!(
            invoke(
                &workspace,
                "transfer_reveal",
                json!({"input":{"transferId":id,"expectedSessionId":sid}})
            )
            .await
            .unwrap(),
            json!({"status":"revealed","targetName":"拍摄清单.pdf"})
        );
        assert_eq!(
            *revealer.0.lock().unwrap(),
            vec![file.clone()],
            "the test revealer must see only the completed file"
        );
        std::fs::remove_file(&file).unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "transfer_reveal",
                json!({"input":{"transferId":id,"expectedSessionId":sid}})
            )
            .await
            .unwrap(),
            json!({"status":"missing_or_replaced","targetName":"拍摄清单.pdf"})
        );
        let removed = invoke(
            &workspace,
            "transfer_remove",
            json!({"input":{"transferIds":[id],"deleteLocalFiles":true,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(removed["snapshot"]["tasks"], json!([]));
        assert_eq!(removed["missingLocalFileNames"], json!(["拍摄清单.pdf"]));
        assert_eq!(removed["failedFileDeletes"], json!([]));
        assert!(!file.exists());
        invoke(
            &workspace,
            "transfer_remove",
            json!({"input":{"transferIds":[id],"deleteLocalFiles":false,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(
            invoke(
                &workspace,
                "transfer_reveal",
                json!({"input":{"transferId":id,"expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "transfer_not_found"
        );
        assert_eq!(fake.resolve_calls(), 2);
    });
}

#[test]
#[cfg(windows)]
fn subscriber_lag_emits_resync_required() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (app, _frames, _fake) =
            transfer_app_in(temp.path(), TransferScenario::Slow, true, picker(vec![]));
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let state = app.state::<AppState>();
        let mut events = state
            .transfer
            .subscribe(sid.as_str().unwrap())
            .await
            .unwrap();
        let grant = default_grant(&workspace, &sid).await;
        let mut ids = Vec::new();
        for request in 0..12 {
            let accepted = enqueue(
                &workspace,
                &sid,
                &format!("req-bulk-{request}"),
                &["fixture-video-2"],
                &grant,
            )
            .await
            .unwrap();
            ids.extend(
                accepted["acceptedTransferIds"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|id| id.as_str().unwrap().to_owned()),
            );
        }
        assert_eq!(ids.len(), 12);
        for _ in 0..16 {
            state
                .transfer
                .control(
                    sid.as_str().unwrap(),
                    ControlAction::Pause,
                    ids.iter().cloned().map(TransferId).collect(),
                )
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            state
                .transfer
                .control(
                    sid.as_str().unwrap(),
                    ControlAction::Resume,
                    ids.iter().cloned().map(TransferId).collect(),
                )
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        // The never-drained subscriber is now full with resync_pending set;
        // free slots, then one more emit must deliver ResyncRequired first.
        for _ in 0..10 {
            events.try_recv().expect("buffered events before overflow");
        }
        state
            .transfer
            .control(
                sid.as_str().unwrap(),
                ControlAction::Pause,
                ids.iter().cloned().map(TransferId).collect(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;
        state
            .transfer
            .control(
                sid.as_str().unwrap(),
                ControlAction::Resume,
                ids.iter().cloned().map(TransferId).collect(),
            )
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        let mut resync = None;
        let mut last_delta_revision = 0u64;
        while let Ok(event) = events.try_recv() {
            match &event {
                TransferEvent::Delta { revision, .. } => {
                    assert!(*revision > last_delta_revision);
                    last_delta_revision = *revision;
                }
                TransferEvent::ResyncRequired { revision, .. } => {
                    assert!(*revision >= last_delta_revision);
                    resync = Some(event.clone());
                }
                TransferEvent::Snapshot(_)
                | TransferEvent::Folders { .. }
                | TransferEvent::Pace { .. }
                | TransferEvent::FolderScan { .. } => {}
            }
        }
        let resync = resync.expect("subscriber lag must emit resync_required");
        let dto = TransferEventDto::try_from(resync).unwrap();
        let value = serde_json::to_value(dto).unwrap();
        assert_eq!(value["kind"], "resync_required");
        assert_eq!(value["sessionId"], sid);
        state
            .transfer
            .control(
                sid.as_str().unwrap(),
                ControlAction::Cancel,
                ids.iter().cloned().map(TransferId).collect(),
            )
            .await
            .unwrap();
    });
}

#[test]
#[cfg(windows)]
fn transfer_errors_use_operation_context_and_retry_recovers() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (app, _frames, fake) = transfer_app_in(
            temp.path(),
            TransferScenario::MidStreamFailOnce,
            true,
            picker(vec![]),
        );
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let grant = default_grant(&workspace, &sid).await;
        let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-archive-1"], &grant)
            .await
            .unwrap();
        let id = accepted["acceptedTransferIds"][0]
            .as_str()
            .unwrap()
            .to_owned();
        let failed = wait_task(&workspace, &sid, &id, "failed").await;
        assert_eq!(failed["transferredBytes"], 131_072);
        assert_eq!(
            failed["error"],
            json!({
                "code":"network_failed","messageKey":"transfer.source_failed",
                "retry":"manual","operationId":"transfer.task"
            })
        );
        invoke(
            &workspace,
            "transfer_retry",
            json!({"input":{"transferIds":[id],"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        wait_task(&workspace, &sid, &id, "completed").await;
        assert_eq!(
            std::fs::metadata(temp.path().join("downloads").join("配乐参考.zip"))
                .unwrap()
                .len(),
            524_288
        );
        let missing = enqueue(&workspace, &sid, "req-missing", &["missing-entry"], &grant)
            .await
            .unwrap();
        assert_eq!(missing["acceptedTransferIds"], json!([]));
        assert_eq!(
            missing["partialFailures"],
            json!([{"entryId":"missing-entry","name":"missing-entry","code":"drive_not_found"}])
        );
        // admission + first attempt + retry attempt + missing-entry admission
        assert_eq!(fake.resolve_calls(), 4);
    });
}

#[test]
#[cfg(windows)]
fn folder_partial_failure_and_link_expiry_refresh_once() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (app, _frames, fake) = transfer_app_in(
            temp.path(),
            TransferScenario::FolderPartial,
            true,
            picker(vec![]),
        );
        let workspace = window(&app, "workspace");
        let sid = session_id(&workspace).await;
        let grant = default_grant(&workspace, &sid).await;
        let accepted = enqueue(
            &workspace,
            &sid,
            "req-folder",
            &["fixture-folder-travel", "fixture-doc-1"],
            &grant,
        )
        .await
        .unwrap();
        assert_eq!(accepted["acceptedTransferIds"].as_array().unwrap().len(), 1);
        let failures = accepted["partialFailures"].as_array().unwrap();
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0]["entryId"], "fixture-folder-travel");
        assert_eq!(failures[0]["name"], "旅行照片");
        assert_eq!(failures[0]["code"], "network_failed");
        wait_all_completed(&workspace, &sid).await;
        let calls_before_replay = fake.calls();
        let replayed = enqueue(
            &workspace,
            &sid,
            "req-folder",
            &["fixture-folder-travel", "fixture-doc-1"],
            &grant,
        )
        .await
        .unwrap();
        assert_eq!(
            replayed["acceptedTransferIds"],
            accepted["acceptedTransferIds"]
        );
        // RequestItem persists no display name; replay falls back to the entry id.
        assert_eq!(replayed["partialFailures"].as_array().unwrap().len(), 1);
        assert_eq!(
            replayed["partialFailures"][0]["entryId"],
            "fixture-folder-travel"
        );
        assert_eq!(replayed["partialFailures"][0]["code"], "network_failed");
        assert_eq!(fake.calls(), calls_before_replay);

        let expired_temp = tempfile::tempdir().unwrap();
        let (expired_app, _frames, expired_fake) = transfer_app_in(
            expired_temp.path(),
            TransferScenario::LinkExpiredOnce,
            true,
            picker(vec![]),
        );
        let expired_workspace = window(&expired_app, "workspace");
        let expired_sid = session_id(&expired_workspace).await;
        let expired_grant = default_grant(&expired_workspace, &expired_sid).await;
        let accepted = enqueue(
            &expired_workspace,
            &expired_sid,
            "req-expire",
            &["fixture-image-1"],
            &expired_grant,
        )
        .await
        .unwrap();
        let id = accepted["acceptedTransferIds"][0].as_str().unwrap();
        wait_task(&expired_workspace, &expired_sid, id, "completed").await;
        // admission resolve + worker resolve + one refresh after expiry
        assert_eq!(expired_fake.resolve_calls(), 3);
        assert_eq!(expired_fake.open_calls(), 2);
    });
}

#[test]
#[cfg(windows)]
fn rebuilt_service_replays_from_store_and_capability_off_keeps_local_queue() {
    scenario(async {
        let temp = tempfile::tempdir().unwrap();
        let (first, _frames, _fake) =
            transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
        let workspace = window(&first, "workspace");
        let sid = session_id(&workspace).await;
        let grant = default_grant(&workspace, &sid).await;
        let accepted = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
            .await
            .unwrap();
        let ids = accepted["acceptedTransferIds"].clone();
        let id = ids[0].as_str().unwrap().to_owned();
        wait_task(&workspace, &sid, &id, "completed").await;
        drop(first);

        let (second, _frames, second_fake) =
            transfer_app_in(temp.path(), TransferScenario::Normal, true, picker(vec![]));
        let workspace = window(&second, "workspace");
        let sid = session_id(&workspace).await;
        let grant = default_grant(&workspace, &sid).await;
        let replayed = enqueue(&workspace, &sid, "req-1", &["fixture-doc-1"], &grant)
            .await
            .unwrap();
        assert_eq!(replayed["acceptedTransferIds"], ids);
        assert_eq!(replayed["snapshot"]["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(replayed["snapshot"]["tasks"][0]["state"], "completed");
        assert_eq!(second_fake.calls(), 0);
        drop(second);

        let (third, _frames, third_fake) =
            transfer_app_in(temp.path(), TransferScenario::Normal, false, picker(vec![]));
        let workspace = window(&third, "workspace");
        let sid = session_id(&workspace).await;
        let restored = snapshot(&workspace, &sid).await;
        assert_eq!(restored["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(restored["tasks"][0]["state"], "completed");
        let grant = default_grant(&workspace, &sid).await;
        assert_eq!(
            enqueue(&workspace, &sid, "req-new", &["fixture-video-1"], &grant)
                .await
                .unwrap_err(),
            json!({
                "code":"unsupported_capability","messageKey":"ipc.unsupported_capability",
                "retry":"none","operationId":"transfer.enqueue_download"
            })
        );
        assert_eq!(
            invoke(
                &workspace,
                "transfer_retry",
                json!({"input":{"transferIds":[id],"expectedSessionId":sid}})
            )
            .await
            .unwrap_err()["code"],
            "unsupported_capability"
        );
        assert_eq!(
            snapshot(&workspace, &sid).await["tasks"][0]["state"],
            "completed"
        );
        assert_eq!(third_fake.calls(), 0);
        invoke(
            &workspace,
            "transfer_remove",
            json!({"input":{"transferIds":[id],"deleteLocalFiles":false,"expectedSessionId":sid}}),
        )
        .await
        .unwrap();
        assert_eq!(snapshot(&workspace, &sid).await["tasks"], json!([]));
    });
}
