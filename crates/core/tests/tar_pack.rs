#[path = "cloud_common/mod.rs"]
mod cloud_common;

use std::sync::atomic::Ordering::Relaxed;

use cloud_common::{CloudFixture, next_snapshot};
use mypikpak_core::{
    cloud::TarCreateInput,
    ledger::{OperationKind, Submission, SubmissionStatus},
};
use mypikpak_domain::{
    cloud::{TarPackRequest, TarTaskSnapshot, TarTaskState},
    error::DomainError,
    transfers::OperationId,
};

fn request(id: &str) -> TarCreateInput {
    TarCreateInput {
        request_id: id.into(),
        request: TarPackRequest {
            entry_ids: vec!["entry-a".into()],
            origin_folder_id: Some("folder-a".into()),
            file_name: "chosen".into(),
        },
    }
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
