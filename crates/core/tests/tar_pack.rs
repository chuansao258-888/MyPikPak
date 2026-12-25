#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "cloud_common/mod.rs"]
mod cloud_common;

use std::sync::atomic::Ordering::Relaxed;

use cloud_common::{CloudFixture, next_snapshot};
use mypikpak_core::{
    cloud::TarCreateInput,
    ledger::{OperationKind, Submission, SubmissionStatus},
};
use mypikpak_domain::{
    cloud::{TarAction, TarPackRequest, TarStop, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

fn request(id: &str) -> TarCreateInput {
    TarCreateInput {
        request_id: id.into(),
        request: TarPackRequest {
            action: TarAction::Pack,
            entry_ids: vec!["entry-a".into()],
            origin_folder_id: Some("folder-a".into()),
            file_name: "chosen".into(),
        },
    }
}

#[tokio::test]
async fn tar_create_validates_name_ids_and_canonical_v4_request_id() {
    let fixture = CloudFixture::new().await;
    for (request_id, name) in [
        ("123e4567-e89b-42d3-a456-426614174101", "bundle.TAR"),
        ("123e4567-e89b-42d3-a456-426614174102", &"a".repeat(196)),
    ] {
        let mut input = request(request_id);
        input.request.file_name = name.into();
        assert!(
            fixture
                .service
                .create_tar_pack(&fixture.sid, input)
                .await
                .is_ok()
        );
    }
    for name in ["bad/name", &"a".repeat(197)] {
        let mut input = request("123e4567-e89b-42d3-a456-426614174103");
        input.request.file_name = name.into();
        assert_eq!(
            fixture.service.create_tar_pack(&fixture.sid, input).await,
            Err(DomainError::TarNameInvalid)
        );
    }
    for (request_id, count) in [
        ("123e4567-e89b-42d3-a456-426614174103", 1),
        ("123e4567-e89b-42d3-a456-426614174104", 1_001),
        ("123E4567-e89b-42d3-a456-426614174105", 1),
    ] {
        let mut input = request(request_id);
        input.request.entry_ids = (0..count).map(|index| format!("entry-{index}")).collect();
        let result = fixture.service.create_tar_pack(&fixture.sid, input).await;
        if count == 1 && request_id.as_bytes()[14] == b'4' && !request_id.contains('E') {
            assert!(result.is_ok());
        } else {
            assert_eq!(result, Err(DomainError::InvalidInput));
        }
    }
}

/// LC-5: the server names the archive (DRV-11 takes no name), so an empty name
/// is a valid request. It never becomes an empty label.
#[tokio::test]
async fn tar_create_accepts_an_empty_name_as_named_by_the_server() {
    let fixture = CloudFixture::new().await;
    let mut events = fixture.subscribe().await;
    let _ = next_snapshot(&mut events).await;
    let mut input = request("123e4567-e89b-42d3-a456-426614174120");
    input.request.file_name = String::new();
    let created = fixture
        .service
        .create_tar_pack(&fixture.sid, input.clone())
        .await
        .expect("an empty name is named by the server");
    assert_eq!(created.state, TarTaskState::Pending);
    assert!(!created.replayed);
    assert_eq!(
        fixture.row(&created.operation_id.0).unwrap().status,
        SubmissionStatus::Pending
    );
    assert_eq!(
        fixture.peer.state.lock().unwrap().tar_requests,
        vec![TarPackRequest {
            action: TarAction::Pack,
            entry_ids: vec!["entry-a".into()],
            origin_folder_id: Some("folder-a".into()),
            file_name: String::new(),
        }]
    );
    // Every frame that shows the task says "no name yet", never an empty name.
    let shown = loop {
        let frame = next_snapshot(&mut events).await;
        if !frame.tar_tasks.is_empty() {
            break frame;
        }
    };
    assert_eq!(shown.tar_tasks.len(), 1);
    assert_eq!(shown.tar_tasks[0].file_name, None);
    let status = fixture
        .service
        .get_tar_status(&fixture.sid, &created.operation_id)
        .await
        .unwrap();
    assert_eq!(status.file_name, None);

    // The same request replays; the same request id with a name is another intent.
    let replay = fixture
        .service
        .create_tar_pack(&fixture.sid, input.clone())
        .await
        .unwrap();
    assert_eq!(replay.operation_id, created.operation_id);
    assert!(replay.replayed);
    input.request.file_name = "chosen".into();
    assert_eq!(
        fixture.service.create_tar_pack(&fixture.sid, input).await,
        Err(DomainError::RequestConflict)
    );
    assert_eq!(fixture.peer.tar_creates.load(Relaxed), 1);

    // A non-empty name keeps its rules: blanks are not "no name".
    let mut blank = request("123e4567-e89b-42d3-a456-426614174121");
    blank.request.file_name = "   ".into();
    assert_eq!(
        fixture.service.create_tar_pack(&fixture.sid, blank).await,
        Err(DomainError::TarNameInvalid)
    );
}

#[tokio::test]
async fn tar_create_replays_conflicts_and_preserves_unknown_receipts() {
    let fixture = CloudFixture::new().await;
    let input = request("123e4567-e89b-42d3-a456-426614174106");
    let first = fixture
        .service
        .create_tar_pack(&fixture.sid, input.clone())
        .await
        .unwrap();
    let replay = fixture
        .service
        .create_tar_pack(&fixture.sid, input)
        .await
        .unwrap();
    assert_eq!(replay.operation_id, first.operation_id);
    assert!(replay.replayed);

    let mut conflict = request("123e4567-e89b-42d3-a456-426614174106");
    conflict.request.file_name = "another".into();
    assert_eq!(
        fixture
            .service
            .create_tar_pack(&fixture.sid, conflict)
            .await,
        Err(DomainError::RequestConflict)
    );

    fixture.peer.state.lock().unwrap().tar_create_error = Some(DomainError::OutcomeUnknown);
    let unknown = fixture
        .service
        .create_tar_pack(
            &fixture.sid,
            request("123e4567-e89b-42d3-a456-426614174107"),
        )
        .await
        .unwrap();
    assert_eq!(unknown.state, TarTaskState::OutcomeUnknown);
    assert_eq!(
        fixture.row(&unknown.operation_id.0).unwrap().status,
        SubmissionStatus::OutcomeUnknown
    );
}

/// LC-54 and LC-56: one path for both directions. A stopped run says which
/// entry stopped it and what was done before, with a code per reason.
#[tokio::test]
async fn lc54_lc56_a_stopped_run_names_the_entry_and_the_reason() {
    use DomainError::{InvalidInput, NetworkFailed, OutcomeUnknown, TarFolderEmpty};
    for (action, error, state, code) in [
        (
            TarAction::Pack,
            TarFolderEmpty,
            TarTaskState::Failed,
            Some("tar_folder_empty"),
        ),
        (
            TarAction::Pack,
            NetworkFailed,
            TarTaskState::Failed,
            Some("tar_pack_failed"),
        ),
        (
            TarAction::Unpack,
            InvalidInput,
            TarTaskState::Failed,
            Some("tar_unpack_refused"),
        ),
        (
            TarAction::Unpack,
            NetworkFailed,
            TarTaskState::Failed,
            Some("tar_unpack_failed"),
        ),
        (
            TarAction::Unpack,
            OutcomeUnknown,
            TarTaskState::OutcomeUnknown,
            None,
        ),
    ] {
        let fixture = CloudFixture::new().await;
        fixture.peer.state.lock().unwrap().tar_stop = Some(TarStop {
            converted: 1,
            error,
        });
        let mut input = request("123e4567-e89b-42d3-a456-426614174130");
        input.request.action = action;
        input.request.file_name = String::new();
        input.request.entry_ids = vec!["c".into(), "a".into(), "b".into()];
        let result = fixture
            .service
            .create_tar_pack(&fixture.sid, input)
            .await
            .unwrap();
        assert_eq!(result.state, state, "{action:?} {error:?}");
        assert_eq!(result.error_code.as_deref(), code, "{action:?} {error:?}");
        assert_eq!(result.converted_ids, ["a"]);
        assert_eq!(result.stopped_id.as_deref(), Some("b"));
    }
}

/// LC-56: an unpack is over with the last answer. No task is left to follow.
#[tokio::test]
async fn lc56_an_unpack_is_confirmed_at_once() {
    let fixture = CloudFixture::new().await;
    let mut input = request("123e4567-e89b-42d3-a456-426614174131");
    input.request.action = TarAction::Unpack;
    input.request.file_name = String::new();
    let result = fixture
        .service
        .create_tar_pack(&fixture.sid, input)
        .await
        .unwrap();
    assert_eq!(result.state, TarTaskState::Confirmed);
    assert_eq!(result.converted_ids, ["entry-a"]);
    assert_eq!(result.stopped_id, None);
    let row = fixture.row(&result.operation_id.0).unwrap();
    assert_eq!(row.status, SubmissionStatus::Confirmed);
    assert_eq!(row.key, "tar:unpack");
    let mut events = fixture.subscribe().await;
    assert!(next_snapshot(&mut events).await.tar_tasks.is_empty());
    assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 0);
}

#[tokio::test]
async fn r9_terminal_tar_status_comes_from_the_ledger_without_provider_reads() {
    for (error, expected) in [
        (None, TarTaskState::Confirmed),
        (Some(DomainError::InvalidInput), TarTaskState::Failed),
    ] {
        let fixture = CloudFixture::new().await;
        fixture.peer.state.lock().unwrap().tar_create_error = error;
        fixture.peer.state.lock().unwrap().tar_status_error = Some(DomainError::NetworkFailed);
        let mut input = request("123e4567-e89b-42d3-a456-426614174132");
        input.request.action = TarAction::Unpack;
        let created = fixture
            .service
            .create_tar_pack(&fixture.sid, input)
            .await
            .unwrap();
        assert_eq!(created.state, expected);
        let status = fixture
            .service
            .get_tar_status(&fixture.sid, &created.operation_id)
            .await;
        assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 0);
        let status = status.unwrap();
        assert_eq!(status.operation_id, created.operation_id);
        assert_eq!(status.state, expected);
    }
}

#[tokio::test]
async fn r10_interrupted_pending_unpack_replays_as_unknown_without_resubmission() {
    let fixture = CloudFixture::new().await;
    let _release = fixture.peer.pause_tar_create();
    let mut input = request("123e4567-e89b-42d3-a456-426614174133");
    input.request.action = TarAction::Unpack;

    // Dropping the create at the provider call leaves only the pending receipt.
    tokio::select! {
        biased;
        _ = fixture.peer.tar_create_entered.notified() => {}
        result = fixture.service.create_tar_pack(&fixture.sid, input.clone()) => {
            panic!("create returned before it could be interrupted: {result:?}");
        }
    }
    let rows = fixture.ledger().rows();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].status, SubmissionStatus::Pending);

    let replay = fixture
        .service
        .create_tar_pack(&fixture.sid, input)
        .await
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.operation_id, rows[0].operation_id);
    assert_eq!(replay.state, TarTaskState::OutcomeUnknown);
    assert!(replay.converted_ids.is_empty());
    assert_eq!(replay.stopped_id, None);
    assert_eq!(fixture.peer.tar_creates.load(Relaxed), 1);
}

#[tokio::test]
async fn tar_create_requires_capability_and_ledger_and_sanitizes_status_fields() {
    let no_capability =
        CloudFixture::build(false, true, true, cloud_common::TestClock::manual()).await;
    assert_eq!(
        no_capability
            .service
            .create_tar_pack(
                &no_capability.sid,
                request("123e4567-e89b-42d3-a456-426614174108")
            )
            .await,
        Err(DomainError::UnsupportedCapability)
    );
    let no_ledger = CloudFixture::build(true, true, false, cloud_common::TestClock::manual()).await;
    assert_eq!(
        no_ledger
            .service
            .create_tar_pack(
                &no_ledger.sid,
                request("123e4567-e89b-42d3-a456-426614174109")
            )
            .await,
        Err(DomainError::UnsupportedCapability)
    );

    let fixture = CloudFixture::new().await;
    let operation = fixture
        .service
        .create_tar_pack(
            &fixture.sid,
            request("123e4567-e89b-42d3-a456-426614174110"),
        )
        .await
        .unwrap()
        .operation_id;
    fixture.peer.state.lock().unwrap().tar.insert(
        operation.0.clone(),
        TarTaskSnapshot {
            operation_id: operation.clone(),
            state: TarTaskState::Failed,
            file_name: Some("data:text/plain,private".into()),
            origin_label: Some("mailto:private@example.test".into()),
            error_code: Some("internal-token-123".into()),
        },
    );
    let view = fixture
        .service
        .get_tar_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(view.file_name, None);
    assert_eq!(view.origin_label, None);
    assert_eq!(view.error_code.as_deref(), Some("tar_pack_failed"));
}

#[tokio::test]
async fn tar_recovery_native_first_frame_precedes_any_provider_status_read() {
    let fixture = CloudFixture::new().await;
    let operation = OperationId("recovered-tar".into());
    fixture.ledger().put(Submission {
        account: fixture.account.clone(),
        operation_id: operation.clone(),
        kind: OperationKind::Cloud,
        request_id: "123e4567-e89b-42d3-a456-426614174001".into(),
        key: "tar:pack".into(),
        digest: "digest".into(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: vec![],
        extract_id: None,
        created_at: 0,
        updated_at: 0,
    });
    fixture.peer.state.lock().unwrap().tar.insert(
        operation.0.clone(),
        TarTaskSnapshot {
            operation_id: operation.clone(),
            state: TarTaskState::Running,
            file_name: Some("chosen.tar".into()),
            origin_label: None,
            error_code: None,
        },
    );

    let mut receiver = fixture.subscribe().await;
    let first = next_snapshot(&mut receiver).await;
    assert_eq!(first.tar_tasks[0].operation_id, operation);
    assert_eq!(first.tar_tasks[0].state, TarTaskState::Pending);
    assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 0);
}

#[tokio::test]
async fn tar_recovery_webview_first_frame_arrives_while_provider_read_is_blocked() {
    let fixture = CloudFixture::new().await;
    let operation = OperationId("blocked-tar".into());
    fixture.ledger().put(Submission {
        account: fixture.account.clone(),
        operation_id: operation.clone(),
        kind: OperationKind::Cloud,
        request_id: "123e4567-e89b-42d3-a456-426614174002".into(),
        key: "tar:pack".into(),
        digest: "digest".into(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: vec![],
        extract_id: None,
        created_at: 0,
        updated_at: 0,
    });
    fixture.peer.state.lock().unwrap().tar.insert(
        operation.0.clone(),
        TarTaskSnapshot {
            operation_id: operation,
            state: TarTaskState::Running,
            file_name: Some("chosen.tar".into()),
            origin_label: None,
            error_code: None,
        },
    );
    let release = fixture.peer.pause_tar_status();
    let mut receiver = fixture.subscribe().await;
    let first = next_snapshot(&mut receiver).await;
    assert_eq!(first.tar_tasks.len(), 1);

    fixture.service.start_recovery(&fixture.sid);
    fixture
        .clock
        .advance(mypikpak_core::cloud::state::POLL_INTERVAL_MS);
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        fixture.peer.tar_status_entered.notified(),
    )
    .await
    .expect("provider status read starts after first frame");
    assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 1);
    assert_eq!(first.tar_tasks[0].state, TarTaskState::Pending);
    release.notify_waiters();
}

#[tokio::test]
async fn tar_explicit_read_during_submit_is_pending_with_zero_provider_reads() {
    let fixture = CloudFixture::new().await;
    let release = fixture.peer.pause_tar_create();
    let service = fixture.service.clone();
    let session = fixture.sid.clone();
    let submit = tokio::spawn(async move {
        service
            .create_tar_pack(&session, request("123e4567-e89b-42d3-a456-426614174003"))
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        fixture.peer.tar_create_entered.notified(),
    )
    .await
    .expect("submit entered private tar gate");
    let operation = fixture.ledger().rows()[0].operation_id.clone();
    let status = fixture
        .service
        .get_tar_status(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(status.state, TarTaskState::Pending);
    assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 0);
    release.notify_waiters();
    submit.await.unwrap().unwrap();
}

#[tokio::test]
async fn tar_commit_gate_allows_held_write_once_and_rejects_epoch_advanced_queued_write() {
    let fixture = CloudFixture::new().await;
    let release = fixture.peer.pause_tar_create();
    let first_service = fixture.service.clone();
    let first_session = fixture.sid.clone();
    let first = tokio::spawn(async move {
        first_service
            .create_tar_pack(
                &first_session,
                request("123e4567-e89b-42d3-a456-426614174004"),
            )
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        fixture.peer.tar_create_entered.notified(),
    )
    .await
    .expect("first write holds tar gate");
    release.notify_waiters();
    assert!(first.await.unwrap().is_ok());
    assert_eq!(fixture.peer.tar_creates.load(Relaxed), 1);

    let release = fixture.peer.pause_tar_create();
    let first_service = fixture.service.clone();
    let first_session = fixture.sid.clone();
    let first = tokio::spawn(async move {
        first_service
            .create_tar_pack(
                &first_session,
                request("123e4567-e89b-42d3-a456-426614174005"),
            )
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        fixture.peer.tar_create_entered.notified(),
    )
    .await
    .expect("second write holds tar gate");
    let queued_service = fixture.service.clone();
    let queued_session = fixture.sid.clone();
    let queued = tokio::spawn(async move {
        queued_service
            .create_tar_pack(
                &queued_session,
                request("123e4567-e89b-42d3-a456-426614174006"),
            )
            .await
    });
    fixture.logout().await;
    let next = fixture.login_as("synthetic-b").await;
    assert_ne!(next, fixture.sid);
    release.notify_waiters();
    assert!(first.await.unwrap().is_ok());
    assert_eq!(queued.await.unwrap(), Err(DomainError::SessionChanged));
    assert_eq!(fixture.peer.tar_creates.load(Relaxed), 2);
    assert_eq!(fixture.ledger().rows().len(), 2);
}

#[tokio::test]
async fn tar_scheme_boundary_32_is_rejected_and_33_is_not_a_bypass() {
    let fixture = CloudFixture::new().await;
    let operation = fixture
        .service
        .create_tar_pack(
            &fixture.sid,
            request("123e4567-e89b-42d3-a456-426614174007"),
        )
        .await
        .unwrap()
        .operation_id;
    let scheme32 = format!("{}:private", "a".repeat(32));
    let scheme33 = format!("{}:private", "a".repeat(33));
    for label in [scheme32, scheme33] {
        fixture.peer.state.lock().unwrap().tar.insert(
            operation.0.clone(),
            TarTaskSnapshot {
                operation_id: operation.clone(),
                state: TarTaskState::Running,
                file_name: Some(label.clone()),
                origin_label: Some(label),
                error_code: None,
            },
        );
        let view = fixture
            .service
            .get_tar_status(&fixture.sid, &operation)
            .await
            .unwrap();
        assert_eq!(view.file_name, None);
        assert_eq!(view.origin_label, None);
    }
}

#[tokio::test]
async fn tar_mismatched_returned_id_causes_zero_wrong_row_updates_or_foreign_projection() {
    let fixture = CloudFixture::new().await;
    let operation = fixture
        .service
        .create_tar_pack(
            &fixture.sid,
            request("123e4567-e89b-42d3-a456-426614174008"),
        )
        .await
        .unwrap()
        .operation_id;
    fixture.peer.state.lock().unwrap().tar.insert(
        operation.0.clone(),
        TarTaskSnapshot {
            operation_id: OperationId("foreign-operation".into()),
            state: TarTaskState::Confirmed,
            file_name: Some("wrong.tar".into()),
            origin_label: None,
            error_code: None,
        },
    );
    assert_eq!(
        fixture
            .service
            .get_tar_status(&fixture.sid, &operation)
            .await,
        Err(DomainError::TarOperationNamespaceMismatch)
    );
    assert_eq!(
        fixture.row(&operation.0).unwrap().status,
        SubmissionStatus::Pending
    );
    let mut events = fixture.subscribe().await;
    let snapshot = next_snapshot(&mut events).await;
    assert!(
        snapshot
            .tar_tasks
            .iter()
            .all(|task| task.operation_id != OperationId("foreign-operation".into()))
    );
    assert!(
        snapshot
            .tar_tasks
            .iter()
            .all(|task| task.state != TarTaskState::Confirmed)
    );
}

#[tokio::test]
async fn tar_subscribe_yields_initial_frame_when_refresh_fails_or_session_changes() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().duplicate_cursor = true;
    let mut receiver = fixture.subscribe().await;
    let first = next_snapshot(&mut receiver).await;
    assert_eq!(first.session_id, fixture.sid);
    assert_eq!(first.revision, 0);

    let fixture_changed = CloudFixture::new().await;
    fixture_changed.peer.state.lock().unwrap().tasks.clear();
    let release = fixture_changed.peer.pause_tar_status();
    let service = fixture_changed.service.clone();
    let sid = fixture_changed.sid.clone();
    let mut rx = service.subscribe(&sid).await.unwrap();
    let initial = next_snapshot(&mut rx).await;
    assert_eq!(initial.session_id, sid);
    fixture_changed.logout().await;
    assert!(service.refresh(&sid).await.is_err());
    release.notify_waiters();
}

#[tokio::test]
async fn tar_explicit_read_during_other_submit_returns_ledger_row_state_with_zero_provider_reads() {
    let fixture = CloudFixture::new().await;
    let confirmed_op = OperationId("confirmed-existing-tar".into());
    let pending_op = OperationId("pending-existing-tar".into());
    fixture.ledger().put(Submission {
        account: fixture.account.clone(),
        operation_id: confirmed_op.clone(),
        kind: OperationKind::Cloud,
        request_id: "123e4567-e89b-42d3-a456-426614174010".into(),
        key: "tar:pack".into(),
        digest: "digest-confirmed".into(),
        status: SubmissionStatus::Confirmed,
        attempts: 0,
        remote_ids: vec![],
        extract_id: None,
        created_at: 0,
        updated_at: 0,
    });
    fixture.ledger().put(Submission {
        account: fixture.account.clone(),
        operation_id: pending_op.clone(),
        kind: OperationKind::Cloud,
        request_id: "123e4567-e89b-42d3-a456-426614174011".into(),
        key: "tar:pack".into(),
        digest: "digest-pending".into(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: vec![],
        extract_id: None,
        created_at: 0,
        updated_at: 0,
    });

    let release = fixture.peer.pause_tar_create();
    let service = fixture.service.clone();
    let session = fixture.sid.clone();
    let submit = tokio::spawn(async move {
        service
            .create_tar_pack(&session, request("123e4567-e89b-42d3-a456-426614174012"))
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(1),
        fixture.peer.tar_create_entered.notified(),
    )
    .await
    .expect("other submit holds tar_commit_lock");

    let confirmed_status = fixture
        .service
        .get_tar_status(&fixture.sid, &confirmed_op)
        .await
        .unwrap();
    assert_eq!(confirmed_status.state, TarTaskState::Confirmed);
    let pending_status = fixture
        .service
        .get_tar_status(&fixture.sid, &pending_op)
        .await
        .unwrap();
    assert_eq!(pending_status.state, TarTaskState::Pending);
    assert_eq!(fixture.peer.tar_statuses.load(Relaxed), 0);

    release.notify_waiters();
    submit.await.unwrap().unwrap();
}
