use std::{sync::Arc, time::Duration};

use mypikpak_core::{
    ledger::{OperationKind, Submission, SubmissionStatus, ports::SubmissionLedgerStore},
    transfers::ports::TransferStore,
};
use mypikpak_desktop::{
    platform::credentials::FakeCredentialStore,
    wiring::{AppState, SearchAssembly},
};
use mypikpak_domain::{
    drive::{DriveListQuery, EntryCategory, EntryId, FilterCategory, SortDirection, SortField},
    error::DomainError,
    search::SearchIndexPhase,
    transfers::{
        OperationId, PrivatePath, RequestItem, RequestItemOutcome, SourceFingerprint,
        SourceGrantId, StagingState, TransferId, TransferRequestRecord, TransferState,
        TransferTask, UploadAdmission, UploadAdmissionItem, UploadCandidate, UploadCandidateKind,
        UploadId, UploadTaskRecord,
    },
};
use mypikpak_provider_fake::{
    auth::{Account, FakeAuth},
    drive::{DriveScenario, FakeDrive},
    search::{FakeSearchSource, SearchScenario},
};
use mypikpak_storage_sqlite::SqliteTransferStore;

use crate::kit::{build_real_state, confirm_operations, nothing_confirmed, timed};

fn seed_old_rows(db: &SqliteTransferStore, account: &str) {
    let dl_req = TransferRequestRecord {
        account_scope: account.to_owned(),
        request_id: "old-dl-req".to_owned(),
        request_digest: "old-dl-digest".to_owned(),
        created_at_ms: 1_700_000_000_000,
        items: vec![RequestItem {
            item_key: "old-e1\u{1f}".to_owned(),
            source_entry_id: EntryId("old-e1".to_owned()),
            outcome: RequestItemOutcome::Accepted,
            transfer_id: Some(TransferId("old-dl-1".to_owned())),
            error_code: None,
        }],
    };
    let dl_task = TransferTask {
        transfer_id: TransferId("old-dl-1".to_owned()),
        account_scope: account.to_owned(),
        request_id: "old-dl-req".to_owned(),
        source_entry_id: EntryId("old-e1".to_owned()),
        source_identity: "id-old-e1".to_owned(),
        display_name: "old.bin".to_owned(),
        category: EntryCategory::Video,
        relative_dir: String::new(),
        total_bytes: Some(1024),
        transferred_bytes: 0,
        state: TransferState::Queued,
        staging_state: StagingState::None,
        staging: None,
        destination_path: PrivatePath("synthetic-destination".to_owned()),
        destination_label: "下载".to_owned(),
        commit: None,
        final_file: None,
        removal_intent: false,
        error_code: None,
        created_at_ms: 1_700_000_000_000,
        updated_at_ms: 1_700_000_000_000,
        completed_at_ms: None,
    };
    db.insert_request_and_tasks(&dl_req, &[dl_task]).unwrap();

    let up_record = UploadTaskRecord {
        transfer_id: TransferId("old-up-1".to_owned()),
        account: account.to_owned(),
        request_id: "old-up-req".to_owned(),
        item_key: "old-grant:0".to_owned(),
        grant_id: SourceGrantId("old-grant".to_owned()),
        source: PrivatePath("old-private-source".to_owned()),
        fingerprint: SourceFingerprint {
            size_bytes: 9,
            modified_at_unix_ms: 1,
            identity: Some("old-id".to_owned()),
            content_hash: None,
        },
        target: None,
        target_label: "根目录".to_owned(),
        relative_dir: String::new(),
        name: "old-up.bin".to_owned(),
        operation: OperationId("old-up-op".to_owned()),
        state: TransferState::Running,
        bytes: 0,
        attempt: 1,
        error: None,
        created_at: 1_700_000_000_000,
        completed_at: None,
        receipt: None,
        needs_reprobe: false,
        create_issued: false,
        remote_file_id: None,
        remote_task_id: None,
    };
    let up_req = TransferRequestRecord {
        account_scope: account.to_owned(),
        request_id: up_record.request_id.clone(),
        request_digest: "upload:old-digest".to_owned(),
        created_at_ms: 1_700_000_000_000,
        items: Vec::new(),
    };
    let up_adm = UploadAdmission {
        request_id: up_record.request_id.clone(),
        expanded_file_count: 1,
        empty_directory_count: 0,
        items: vec![UploadAdmissionItem {
            candidate: UploadCandidate {
                source_grant_id: up_record.grant_id.clone(),
                kind: UploadCandidateKind::File,
                display_name: up_record.name.clone(),
                relative_dir: String::new(),
                file_count: 1,
                total_bytes: 9,
            },
            upload_id: Some(UploadId("old-up-1".to_owned())),
            empty_directory: false,
            error_code: None,
        }],
    };
    db.admit_upload(&up_req, &up_adm, &[up_record]).unwrap();

    db.issue_operation(&Submission {
        account: account.to_owned(),
        operation_id: OperationId("old-cloud-op".to_owned()),
        kind: OperationKind::Cloud,
        request_id: "old-cloud-req".to_owned(),
        key: "magnet:old".to_owned(),
        digest: "digest:old".to_owned(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: vec![],
        extract_id: None,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
    })
    .unwrap();
}

#[test]
fn stored_session_with_disabled_login_calls_no_auth_port() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let h = build_real_state(&nothing_confirmed(), true, vec![]);
        let mut sub = timed(h.state.session.subscribe()).await;
        let projection = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap();
        assert!(projection.session.is_none());
        let _ = tokio::time::timeout(Duration::from_millis(50), sub.recv()).await;
        assert_eq!(h.auth.count(), 0);
        assert_eq!(h.api.count(), 0);
    });
}

#[test]
fn old_rows_with_disabled_operations_send_no_request() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let h = build_real_state(&confirm_operations(&["auth.session.login"]), true, vec![]);
        let account = Account::A.credential().account_scope;
        seed_old_rows(&h.db, &account);

        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let _ = h.state.transfer.subscribe(&sid).await;
        let _ = h.state.cloud.subscribe(&sid).await;
        let _ = h.state.search.status(&sid);
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        assert_eq!(h.api.count(), 0);
        assert_eq!(h.content.count(), 0);
        assert_eq!(h.objects.count(), 0);
    });
}

#[test]
fn disabled_ports_are_not_passed_to_services() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        // Only login is confirmed so we can open a session and exercise every
        // service's background / status paths when all other ports are disabled.
        let h = build_real_state(&confirm_operations(&["auth.session.login"]), true, vec![]);
        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;

        // SearchIndexSource must be None when drive operations are disabled, so
        // status() never starts a background build against PikPakDrive.
        let status = h.state.search.status(&sid).unwrap();
        assert_eq!(status.phase, SearchIndexPhase::NotBuilt);
        for _ in 0..5 {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        assert_eq!(
            h.state.search.status(&sid).unwrap().phase,
            SearchIndexPhase::NotBuilt
        );

        // Cloud recovery & polling must not touch CloudRemote / ArchiveRemote.
        h.state.cloud.start_recovery(&sid);
        let _ = h.state.cloud.set_polling(&sid, true).await;
        for _ in 0..3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // Account summary, playback, upload picker, drive, transfer all stay silent.
        let summary = timed(h.state.account.get_security_summary(&sid))
            .await
            .unwrap();
        assert!(!summary.summary_available);
        assert!(matches!(
            timed(
                h.state
                    .playback
                    .open(&sid, "viewer-1", EntryId("e-1".into()))
            )
            .await,
            Err(DomainError::UnsupportedCapability)
        ));
        assert_eq!(
            timed(h.state.pick_upload_sources(&sid, false)).await,
            Err(DomainError::UnsupportedCapability)
        );

        assert_eq!(h.api.count(), 0);
        assert_eq!(h.content.count(), 0);
        assert_eq!(h.objects.count(), 0);
    });
}

#[test]
fn fake_assembly_keeps_every_port() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let dir = tempfile::tempdir().unwrap();
        let db = Arc::new(SqliteTransferStore::open(&dir.path().join("fake.sqlite3")).unwrap());
        let state = AppState::with_search_services(
            "fake-ports-test".into(),
            Arc::new(FakeCredentialStore::new(Some(Account::A.credential()))),
            Arc::new(FakeDrive::with_tree(
                FakeDrive::new_shared_tree(),
                DriveScenario::Normal,
            )),
            None,
            SearchAssembly::new(
                Some(Arc::new(FakeSearchSource::new(
                    SearchScenario::Normal,
                    None,
                ))),
                Some(db),
                None,
            ),
        )
        .unwrap();
        let sid = timed(state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let page = timed(state.drive.list_directory(
            &sid,
            DriveListQuery {
                parent_id: None,
                sort_field: SortField::Name,
                sort_direction: SortDirection::Asc,
                folders_first: true,
                filter_category: FilterCategory::All,
                cursor: None,
            },
        ))
        .await
        .unwrap();
        assert!(!page.items.is_empty());

        let mut ready = false;
        for _ in 0..200 {
            if state.search.status(&sid).unwrap().phase == SearchIndexPhase::Active {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(ready, "Fake assembly must keep SearchIndexSource");
        let _ = FakeAuth::default();
    });
}

#[test]
fn media_content_uses_the_injected_content_port() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let image_entry = serde_json::json!({
            "id": "img-1",
            "parent_id": "",
            "name": "photo.png",
            "kind": "drive#file",
            "mime_type": "image/png",
            "size": "8",
            "created_time": "2025-01-01T00:00:00Z",
            "modified_time": "2025-01-01T00:00:00Z",
            "web_content_link": "https://content.example/photo.png"
        });
        let siblings_page = serde_json::json!({
            "files": [image_entry.clone()],
            "next_page_token": ""
        });
        let ok = |body| Ok(mypikpak_provider_pikpak::ApiResponse { status: 200, body });
        let h = build_real_state(
            &confirm_operations(&["auth.session.login", "media.stream.resolve"]),
            true,
            vec![
                ok(image_entry.clone()),
                ok(image_entry.clone()),
                ok(siblings_page),
                ok(image_entry),
            ],
        );
        let png_bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        h.content.push_ok_bytes(png_bytes.clone());

        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let opened = timed(
            h.state
                .playback
                .open(&sid, "viewer-1", EntryId("img-1".into())),
        )
        .await
        .unwrap();
        let media = timed(h.state.playback.read_image(&opened.key, &sid))
            .await
            .unwrap();
        assert_eq!(media.bytes, png_bytes);
        assert_eq!(media.mime, "image/png");
        assert_eq!(h.content.count(), 1);
    });
}

#[test]
fn video_without_controller_is_unsupported() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let video_entry = serde_json::json!({
            "id": "vid-1",
            "parent_id": "",
            "name": "clip.mp4",
            "kind": "drive#file",
            "mime_type": "video/mp4",
            "size": "1024",
            "created_time": "2025-01-01T00:00:00Z",
            "modified_time": "2025-01-01T00:00:00Z",
            "medias": [{
                "media_id": "m-1",
                "is_origin": true,
                "is_visible": true,
                "link": { "url": "https://stream.example/clip.mp4" },
                "video": { "duration": 60, "height": 1080 }
            }]
        });
        let siblings_page = serde_json::json!({
            "files": [video_entry.clone()],
            "next_page_token": ""
        });
        let ok = |body| Ok(mypikpak_provider_pikpak::ApiResponse { status: 200, body });
        let h = build_real_state(
            &confirm_operations(&["auth.session.login", "media.stream.resolve"]),
            true,
            vec![
                ok(video_entry.clone()),
                ok(video_entry.clone()),
                ok(siblings_page),
                ok(video_entry),
            ],
        );
        let sid = timed(h.state.session.restore_or_get_session())
            .await
            .unwrap()
            .session
            .unwrap()
            .session_id;
        let err = timed(
            h.state
                .playback
                .open(&sid, "viewer-1", EntryId("vid-1".into())),
        )
        .await
        .expect_err("video without controller must fail");
        assert_eq!(err, DomainError::UnsupportedCapability);
        assert!(!h.state.playback.has_window("viewer-1"));
        assert_eq!(h.state.playback.active_window_count(), 0);
        let history = h
            .state
            .play_history
            .list(&sid, mypikpak_domain::playback::HistoryFilter::All)
            .unwrap();
        assert!(history.is_empty());
    });
}
