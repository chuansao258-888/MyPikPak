#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

#[path = "support/budget.rs"]
mod budget_support;

use budget_support::budget;
use std::time::{Duration, Instant};

use common::{Fixture, TestClock, sample_task};
use mypikpak_core::transfers::ControlAction;
use mypikpak_domain::{
    error::DomainError,
    transfers::{TransferId, TransferState},
};

fn seed_tasks(fixture: &Fixture, count: usize, state: TransferState) -> Vec<TransferId> {
    (0..count)
        .map(|index| {
            let id = TransferId(format!("batch-{index:04}"));
            let mut task = sample_task(&id.0, "synthetic-a", 1_000_000_000);
            task.state = state;
            if state == TransferState::Failed {
                task.error_code = Some("network_failed".into());
            }
            fixture.store.put_task(task);
            id
        })
        .collect()
}

fn batch_write_count(fixture: &Fixture) -> usize {
    fixture
        .store
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| **call == "save_task_states")
        .count()
}

#[tokio::test]
async fn ctl_batch_pause_resume_retry_single_store_write() {
    let fixture = Fixture::build(true, true, TestClock::manual(), 1);
    for index in 0..8 {
        fixture.remote.add_file(
            &format!("entry-{index}"),
            &format!("batch-{index}.bin"),
            mypikpak_domain::drive::EntryCategory::Other,
            1_000_000_000,
        );
    }
    let session = fixture.login("synthetic-a").await;
    let _accepted_ids = fixture
        .enqueue(
            &session,
            "batch-pause",
            &[
                "entry-0", "entry-1", "entry-2", "entry-3", "entry-4", "entry-5", "entry-6",
                "entry-7",
            ],
        )
        .await
        .unwrap()
        .accepted_transfer_ids;

    let queued_ids: Vec<_> = fixture
        .service
        .snapshot(&session)
        .await
        .unwrap()
        .tasks
        .into_iter()
        .filter(|task| task.state == TransferState::Queued)
        .map(|task| task.transfer_id)
        .collect();
    assert!(!queued_ids.is_empty());
    fixture.store.calls.lock().unwrap().clear();
    let paused = fixture
        .control(&session, ControlAction::Pause, &queued_ids)
        .await
        .unwrap();
    assert_eq!(paused.skipped_count, 0);
    assert_eq!(batch_write_count(&fixture), 1);

    fixture.store.calls.lock().unwrap().clear();
    let resumed = fixture
        .control(&session, ControlAction::Resume, &queued_ids)
        .await
        .unwrap();
    assert_eq!(resumed.skipped_count, 0);
    assert_eq!(batch_write_count(&fixture), 1);

    let retry_fixture = Fixture::build(true, true, TestClock::manual(), 1);
    let retry_ids = seed_tasks(&retry_fixture, 2, TransferState::Failed);
    let retry_session = retry_fixture.login("synthetic-a").await;
    retry_fixture
        .service
        .snapshot(&retry_session)
        .await
        .unwrap();
    retry_fixture.store.calls.lock().unwrap().clear();
    let retried = retry_fixture
        .control(&retry_session, ControlAction::Retry, &retry_ids)
        .await
        .unwrap();
    assert_eq!(retried.skipped_count, 0);
    assert!(
        retried
            .snapshot
            .tasks
            .iter()
            .all(|task| task.error_code.is_none())
    );
    assert_eq!(batch_write_count(&retry_fixture), 1);
}

#[tokio::test]
async fn ctl_batch_write_failure_leaves_memory_unchanged() {
    let fixture = Fixture::new();
    let ids = seed_tasks(&fixture, 3, TransferState::Failed);
    let session = fixture.login("synthetic-a").await;
    fixture.service.snapshot(&session).await.unwrap();
    let before = fixture.service.snapshot(&session).await.unwrap();
    fixture.store.calls.lock().unwrap().clear();
    *fixture.store.fail_next.lock().unwrap() =
        Some(mypikpak_core::transfers::ports::StorageError::Failed);

    let error = fixture
        .control(&session, ControlAction::Retry, &ids)
        .await
        .unwrap_err();
    assert_eq!(error, DomainError::StorageFailed);
    let after = fixture.service.snapshot(&session).await.unwrap();
    let state_of = |snapshot: &mypikpak_core::transfers::TransferSnapshot| {
        snapshot
            .tasks
            .iter()
            .map(|task| {
                (
                    task.transfer_id.clone(),
                    task.state,
                    task.transferred_bytes,
                    task.error_code.clone(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(state_of(&after), state_of(&before));
    assert_eq!(batch_write_count(&fixture), 1);
}

#[tokio::test]
async fn ctl_1344_tasks_under_100ms() {
    let mut call_durations = Vec::new();
    let mut transaction_durations = Vec::new();

    for _ in 0..3 {
        let fixture = Fixture::build(true, true, TestClock::manual(), 1);
        let ids = seed_tasks(&fixture, 1_344, TransferState::Queued);
        for index in 0..1_344 {
            fixture.remote.add_file(
                &format!("entry-batch-{index:04}"),
                &format!("batch-{index:04}.bin"),
                mypikpak_domain::drive::EntryCategory::Other,
                1_000_000_000,
            );
        }
        let session = fixture.login("synthetic-a").await;
        fixture.service.snapshot(&session).await.unwrap();
        fixture
            .control(&session, ControlAction::Resume, &ids)
            .await
            .unwrap();
        fixture.store.calls.lock().unwrap().clear();

        let started = Instant::now();
        let outcome = fixture
            .control(&session, ControlAction::Pause, &ids)
            .await
            .unwrap();
        call_durations.push(started.elapsed());
        assert_eq!(outcome.skipped_count, 0, "all tasks must be pausable");
        assert_eq!(batch_write_count(&fixture), 1);
        transaction_durations.push(fixture.store.batch_write_elapsed.lock().unwrap().unwrap());
    }

    let best_call = *call_durations.iter().min().unwrap();
    let best_transaction = *transaction_durations.iter().min().unwrap();
    eprintln!(
        "ctl_1344_tasks_under_100ms best_call={best_call:?} best_transaction={best_transaction:?}"
    );
    assert!(
        best_call <= budget(Duration::from_millis(100)),
        "best control call was {best_call:?}"
    );
    assert!(
        best_transaction <= budget(Duration::from_millis(50)),
        "best batch write was {best_transaction:?}"
    );
}
