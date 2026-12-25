#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
mod cloud_common;

use std::time::Duration;

use cloud_common::{CloudFixture, input, line, next_snapshot, no_snapshot, task};
use mypikpak_core::{
    cloud::{ReconcileOutcome, state::POLL_INTERVAL_MS},
    ledger::{OperationKind, Submission, SubmissionStatus},
};
use mypikpak_domain::{
    cloud::{CloudTaskId, CloudTaskKind, CloudTaskState},
    error::DomainError,
    transfers::OperationId,
};

#[tokio::test]
async fn reconcile_confirmed_updates_the_ledger_once() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().lost_create_after_effect = true;
    fixture
        .create(input(
            "req-lost",
            vec![line(
                0,
                CloudTaskKind::Url,
                Some("https://example.com/a.bin"),
                None,
                "op-1",
            )],
        ))
        .await
        .unwrap();
    let operation = OperationId("op-1".into());
    let reconciled = fixture
        .service
        .reconcile_submission(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(
        reconciled.outcome,
        ReconcileOutcome::Confirmed(CloudTaskId("task-1".into()))
    );
    assert_eq!(fixture.peer.counters().3, 1);
    let row = fixture.row("op-1").unwrap();
    assert_eq!(row.status, SubmissionStatus::Confirmed);
    assert_eq!(row.remote_ids, ["task-1"]);

    let again = fixture
        .service
        .reconcile_submission(&fixture.sid, &operation)
        .await
        .unwrap();
    assert_eq!(
        again.outcome,
        ReconcileOutcome::Confirmed(CloudTaskId("task-1".into()))
    );
    assert_eq!(
        fixture.peer.counters().3,
        1,
        "confirmed rows do not re-query"
    );
}

#[tokio::test]
async fn reconcile_absent_fails_and_unknown_stays_outcome_unknown() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().lost_create_after_effect = true;
    fixture.peer.state.lock().unwrap().reconcile =
        Some(mypikpak_core::cloud::ports::CloudTaskResult::Absent);
    fixture
        .create(input(
            "req-absent",
            vec![line(
                0,
                CloudTaskKind::Url,
                Some("https://example.com/a.bin"),
                None,
                "op-absent",
            )],
        ))
        .await
        .unwrap();
    let failed = fixture
        .service
        .reconcile_submission(&fixture.sid, &OperationId("op-absent".into()))
        .await
        .unwrap();
    assert_eq!(failed.outcome, ReconcileOutcome::Failed);
    assert_eq!(
        fixture.row("op-absent").unwrap().status,
        SubmissionStatus::Failed
    );

    let unknown = CloudFixture::new().await;
    unknown.peer.state.lock().unwrap().lost_create_after_effect = true;
    unknown.peer.state.lock().unwrap().reconcile =
        Some(mypikpak_core::cloud::ports::CloudTaskResult::Unknown);
    unknown
        .create(input(
            "req-unknown",
            vec![line(
                0,
                CloudTaskKind::Magnet,
                Some("magnet:?xt=urn:btih:still-unknown"),
                None,
                "op-unknown",
            )],
        ))
        .await
        .unwrap();
    let operation = OperationId("op-unknown".into());
    for expected_calls in 1..=2 {
        let result = unknown
            .service
            .reconcile_submission(&unknown.sid, &operation)
            .await
            .unwrap();
        assert_eq!(result.outcome, ReconcileOutcome::Unknown);
        assert_eq!(
            unknown.row("op-unknown").unwrap().status,
            SubmissionStatus::OutcomeUnknown
        );
        assert_eq!(unknown.peer.counters().3, expected_calls);
    }
}

#[tokio::test]
async fn reconcile_rejects_missing_foreign_and_failed_rows() {
    let fixture = CloudFixture::new().await;
    assert_eq!(
        fixture
            .service
            .reconcile_submission(&fixture.sid, &OperationId("missing".into()))
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );
    assert_eq!(fixture.peer.counters().3, 0);

    fixture.ledger().put(Submission {
        account: fixture.account.clone(),
        operation_id: OperationId("up-1".into()),
        kind: OperationKind::Upload,
        request_id: "req-up".into(),
        key: "0".into(),
        digest: "upload:digest".into(),
        status: SubmissionStatus::Pending,
        attempts: 0,
        remote_ids: Vec::new(),
        extract_id: None,
        created_at: 0,
        updated_at: 0,
    });
    assert_eq!(
        fixture
            .service
            .reconcile_submission(&fixture.sid, &OperationId("up-1".into()))
            .await
            .err(),
        Some(DomainError::TaskNotFound)
    );

    fixture
        .create(input(
            "req-failed",
            vec![line(
                0,
                CloudTaskKind::Url,
                Some("https://example.com/reject.bin"),
                None,
                "op-failed",
            )],
        ))
        .await
        .unwrap();
    assert_eq!(
        fixture.row("op-failed").unwrap().status,
        SubmissionStatus::Failed
    );
    let result = fixture
        .service
        .reconcile_submission(&fixture.sid, &OperationId("op-failed".into()))
        .await
        .unwrap();
    assert_eq!(result.outcome, ReconcileOutcome::Failed);
    assert_eq!(fixture.peer.counters().3, 0);
}

#[tokio::test]
async fn pending_submissions_disappear_from_listing_after_reconcile() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().lost_create_after_effect = true;
    fixture
        .create(input(
            "req-pending",
            vec![line(
                0,
                CloudTaskKind::Url,
                Some("https://example.com/a.bin"),
                None,
                "op-pending",
            )],
        ))
        .await
        .unwrap();
    let listing = fixture
        .service
        .list_tasks(&fixture.sid, None)
        .await
        .unwrap();
    assert_eq!(listing.pending.len(), 1);
    fixture
        .service
        .reconcile_submission(&fixture.sid, &OperationId("op-pending".into()))
        .await
        .unwrap();
    let listing = fixture
        .service
        .list_tasks(&fixture.sid, None)
        .await
        .unwrap();
    assert!(listing.pending.is_empty());
}

#[tokio::test]
async fn subscription_refreshes_share_one_polling_loop_and_revision() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 250, 4096)];
    let mut first = fixture.subscribe().await;
    let boot = next_snapshot(&mut first).await;
    assert_eq!(boot.revision, 0);
    let initial = next_snapshot(&mut first).await;
    assert_eq!(initial.revision, 1);
    assert!(initial.polling);
    assert!(!initial.unavailable);
    assert_eq!(initial.active.len(), 1);
    assert_eq!(initial.total_bytes, 4096);
    assert_eq!(initial.transferred_bytes, 1024);

    let mut second = fixture.subscribe().await;
    let second_boot = next_snapshot(&mut second).await;
    assert_eq!(second_boot.revision, 1);
    let shared_a = next_snapshot(&mut first).await;
    let shared_b = next_snapshot(&mut second).await;
    assert_eq!(shared_a.revision, shared_b.revision);

    fixture.peer.state.lock().unwrap().tasks[0].progress_permille = 900;
    fixture.clock.advance(POLL_INTERVAL_MS);
    let tick_a = next_snapshot(&mut first).await;
    let tick_b = next_snapshot(&mut second).await;
    assert_eq!(tick_a.revision, tick_b.revision);
    assert!(tick_a.revision > shared_a.revision);
    assert_eq!(tick_a.active[0].progress_permille, 900);
    assert_eq!(tick_a.transferred_bytes, 3686);
}

#[tokio::test]
async fn vanished_active_tasks_resolve_to_completed_or_outcome_unknown() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![
        task("t1", CloudTaskState::Running, 500, 1000),
        task("t2", CloudTaskState::Running, 10, 1000),
    ];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert_eq!(initial.active.len(), 2);

    fixture.peer.state.lock().unwrap().tasks = vec![
        task("t1", CloudTaskState::Completed, 1000, 1000),
        task("t2", CloudTaskState::Running, 20, 1000),
    ];
    fixture.clock.advance(POLL_INTERVAL_MS);
    let resolved = next_snapshot(&mut events).await;
    assert_eq!(resolved.active.len(), 1);
    assert_eq!(resolved.active[0].task_id.0, "t2");
    assert_eq!(resolved.completed_count, 1);
    assert_eq!(resolved.failed_count, 0);
    assert!(resolved.unresolved.is_empty());

    fixture.peer.state.lock().unwrap().tasks.clear();
    fixture.clock.advance(POLL_INTERVAL_MS);
    let unknown = next_snapshot(&mut events).await;
    assert!(unknown.active.is_empty());
    assert_eq!(unknown.unresolved.len(), 1);
    assert_eq!(unknown.unresolved[0].task_id.0, "t2");
    assert_eq!(unknown.unresolved[0].state, CloudTaskState::OutcomeUnknown);
    assert_eq!(
        unknown.unresolved[0].error_code.as_deref(),
        Some("task_not_found")
    );
    assert_eq!(unknown.completed_count, 1, "unresolved tasks are not done");
}

#[tokio::test]
async fn duplicate_cursors_mark_polling_unavailable_then_recover() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Queued, 0, 1024)];
    fixture.peer.state.lock().unwrap().duplicate_cursor = true;
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let failed = next_snapshot(&mut events).await;
    assert!(failed.unavailable);
    assert!(failed.active.is_empty());
    assert_eq!(
        fixture.service.refresh(&fixture.sid).await.err(),
        Some(DomainError::PaginationLimit)
    );
    let failed_again = next_snapshot(&mut events).await;
    assert!(failed_again.unavailable);

    fixture.peer.state.lock().unwrap().duplicate_cursor = false;
    fixture.clock.advance(POLL_INTERVAL_MS);
    let recovered = next_snapshot(&mut events).await;
    assert!(!recovered.unavailable);
    assert_eq!(recovered.active.len(), 1);
}

#[tokio::test]
async fn set_polling_pauses_and_resumes_the_loop() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Queued, 0, 1024)];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    assert!(
        !fixture
            .service
            .set_polling(&fixture.sid, false)
            .await
            .unwrap()
    );
    let paused = next_snapshot(&mut events).await;
    assert!(!paused.polling);
    fixture.clock.advance(POLL_INTERVAL_MS);
    tokio::time::timeout(Duration::from_millis(300), events.next_event())
        .await
        .expect_err("paused polling must not refresh");

    assert!(
        fixture
            .service
            .set_polling(&fixture.sid, true)
            .await
            .unwrap()
    );
    let resumed = next_snapshot(&mut events).await;
    assert!(resumed.polling);
    fixture.clock.advance(POLL_INTERVAL_MS);
    let tick = next_snapshot(&mut events).await;
    assert!(tick.revision > resumed.revision);
}

#[tokio::test]
async fn logout_stops_polling_and_rejects_cloud_calls() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Queued, 0, 1024)];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;
    fixture.logout().await;
    assert_eq!(
        fixture.service.refresh(&fixture.sid).await.err(),
        Some(DomainError::SessionChanged)
    );
    assert_eq!(
        fixture.service.set_polling(&fixture.sid, false).await.err(),
        Some(DomainError::SessionChanged)
    );
    assert_eq!(
        fixture
            .service
            .remove_task(&fixture.sid, &CloudTaskId("t1".into()), false)
            .await
            .err(),
        Some(DomainError::SessionChanged)
    );
    fixture.clock.advance(POLL_INTERVAL_MS);
    no_snapshot(&mut events).await;
    assert_eq!(fixture.peer.counters().4, 0);
}

#[tokio::test]
async fn validation_precedes_reconcile_provider_calls() {
    let fixture = CloudFixture::new().await;
    assert_eq!(
        fixture
            .service
            .reconcile_submission(&fixture.sid, &OperationId("bad\nid".into()))
            .await
            .err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(fixture.peer.counters().3, 0);
}

#[tokio::test]
async fn r6_unknown_detail_remains_unresolved_until_it_completes() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let initial = next_snapshot(&mut events).await;
    assert_eq!(initial.active.len(), 1);
    let (_, mut terminal) = fixture.service.observe_terminal();

    fixture.peer.state.lock().unwrap().tasks[0].state = CloudTaskState::OutcomeUnknown;
    fixture.service.refresh(&fixture.sid).await.unwrap();
    let unknown = next_snapshot(&mut events).await;
    assert!(unknown.active.is_empty());
    assert!(unknown.finished.is_empty());
    assert_eq!(unknown.unresolved.len(), 1);
    assert_eq!(unknown.unresolved[0].task_id.0, "t1");
    assert_eq!(unknown.unresolved[0].state, CloudTaskState::OutcomeUnknown);
    assert!(terminal.try_recv().is_err());

    fixture.peer.state.lock().unwrap().tasks[0].state = CloudTaskState::Completed;
    fixture.service.refresh(&fixture.sid).await.unwrap();
    let settled = next_snapshot(&mut events).await;
    assert!(settled.unresolved.is_empty());
    assert_eq!(settled.finished.len(), 1);
    assert_eq!(settled.finished[0].state, CloudTaskState::Completed);
    assert_eq!(terminal.try_recv().unwrap().task_id, "t1");
    assert!(terminal.try_recv().is_err());
}

#[tokio::test]
async fn r7_completed_page_supplies_the_full_finished_record() {
    let fixture = CloudFixture::new().await;
    fixture.peer.state.lock().unwrap().tasks = vec![task("t1", CloudTaskState::Running, 200, 1000)];
    let mut events = fixture.subscribe().await;
    let _boot = next_snapshot(&mut events).await;
    let _initial = next_snapshot(&mut events).await;

    fixture.peer.state.lock().unwrap().tasks.clear();
    fixture.service.refresh(&fixture.sid).await.unwrap();
    let missing = next_snapshot(&mut events).await;
    assert_eq!(
        missing.unresolved[0].error_code.as_deref(),
        Some("task_not_found")
    );

    {
        let mut state = fixture.peer.state.lock().unwrap();
        state.get_error = Some(DomainError::TaskNotFound);
        let mut completed = task("t1", CloudTaskState::Completed, 1000, 2000);
        completed.file_name = "finished.bin".into();
        completed.kind = CloudTaskKind::Magnet;
        state.tasks = vec![completed];
    }
    fixture.service.refresh(&fixture.sid).await.unwrap();
    let settled = next_snapshot(&mut events).await;
    assert!(settled.unresolved.is_empty());
    assert_eq!(settled.finished.len(), 1);
    let finished = &settled.finished[0];
    assert_eq!(finished.task_id.0, "t1");
    assert_eq!(finished.kind, CloudTaskKind::Magnet);
    assert_eq!(finished.state, CloudTaskState::Completed);
    assert_eq!(finished.file_name, "finished.bin");
    assert_eq!(finished.size_bytes, Some(2000));
    assert_eq!(finished.progress_permille, 1000);
    assert_eq!(finished.error_code, None);
}
