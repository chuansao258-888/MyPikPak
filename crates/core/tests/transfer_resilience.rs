#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, TestClock, drain_events, view_of};
use mypikpak_core::transfers::{ControlAction, TransferEvent, TransferUpdate};
use mypikpak_domain::{drive::EntryCategory, error::DomainError, transfers::TransferState};

#[tokio::test]
async fn subscription_sends_snapshot_first_then_strictly_incrementing_deltas() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "events.bin", EntryCategory::Other, 100_000);
    let session = f.login("synthetic-a").await;
    let mut events = f.service.subscribe(&session).await.unwrap();
    let first = events.recv().await.unwrap();
    assert!(
        matches!(first, TransferEvent::Snapshot(snapshot) if snapshot.revision == 0 && snapshot.tasks.is_empty())
    );
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    let mut revision = 0;
    let mut saw_completed = false;
    for event in drain_events(&mut events) {
        match event {
            TransferEvent::Delta {
                session_id,
                revision: next,
                update,
            } => {
                assert_eq!(session_id, session);
                assert_eq!(next, revision + 1);
                revision = next;
                if let TransferUpdate::Task(view) = update
                    && view.state == TransferState::Completed
                {
                    saw_completed = true;
                }
            }
            other => panic!("unexpected event after snapshot: {other:?}"),
        }
    }
    assert!(revision >= 2);
    assert!(saw_completed);
    let mut second = f.service.subscribe(&session).await.unwrap();
    assert!(
        matches!(second.recv().await.unwrap(), TransferEvent::Snapshot(snapshot) if snapshot.revision == revision)
    );
}

#[tokio::test]
async fn session_switch_stops_old_workers_and_restores_paused_on_return() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "switch.bin", EntryCategory::Other, 200_000);
    let (entered, release) = f.remote.gate_first_chunk();
    let session_a = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session_a, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered.await.unwrap();
    f.logout(&session_a).await;
    let session_b = f.login("synthetic-b").await;
    drop(release);
    assert_ne!(session_a, session_b);
    let snapshot_b = f.service.snapshot(&session_b).await.unwrap();
    assert!(snapshot_b.tasks.is_empty());
    let skipped = f
        .control(&session_b, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(skipped.skipped_count, 1);
    assert_eq!(f.store.task(&id).unwrap().state, TransferState::Paused);
    assert_eq!(
        f.service.snapshot(&session_a).await.err(),
        Some(DomainError::SessionChanged)
    );
    f.logout(&session_b).await;
    let session_a2 = f.login("synthetic-a").await;
    assert_ne!(session_a, session_a2);
    let snapshot = f.service.snapshot(&session_a2).await.unwrap();
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(snapshot.tasks[0].state, TransferState::Paused);
    f.control(
        &session_a2,
        ControlAction::Resume,
        std::slice::from_ref(&id),
    )
    .await
    .unwrap();
    f.wait_state(&session_a2, &id, TransferState::Completed)
        .await;
}

#[tokio::test]
async fn capability_off_rejects_enqueue_resume_and_retry_without_side_effects() {
    let f = Fixture::build(false, true, TestClock::auto(), 0);
    f.remote
        .add_file("e1", "off.bin", EntryCategory::Other, 1024);
    let session = f.login("synthetic-a").await;
    assert_eq!(
        f.enqueue(&session, "req-1", &["e1"]).await.err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(f.remote.resolve_count(), 0);
    assert_eq!(f.store.task_count(), 0);
    let mut task = common::sample_task("t-off", "synthetic-a", 1024);
    task.state = TransferState::Paused;
    f.store.put_task(task.clone());
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert_eq!(snapshot.tasks.len(), 1);
    assert_eq!(
        f.control(&session, ControlAction::Resume, &[task.transfer_id.clone()])
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(
        f.control(&session, ControlAction::Retry, &[task.transfer_id.clone()])
            .await
            .err(),
        Some(DomainError::UnsupportedCapability)
    );
    assert_eq!(
        f.store.task(&task.transfer_id).unwrap().state,
        TransferState::Paused
    );
    assert_eq!(f.remote.resolve_count(), 0);
    let paused = f
        .control(&session, ControlAction::Pause, &[task.transfer_id.clone()])
        .await
        .unwrap();
    assert_eq!(paused.skipped_count, 1);
}

#[tokio::test]
async fn storage_failure_keeps_login_usable_and_fails_running_task_safely() {
    let f = Fixture::build(true, false, TestClock::auto(), 0);
    let session = f.login("synthetic-a").await;
    assert_eq!(
        f.service.snapshot(&session).await.err(),
        Some(DomainError::StorageFailed)
    );
    assert_eq!(
        f.enqueue(&session, "req-1", &["e1"]).await.err(),
        Some(DomainError::StorageFailed)
    );

    let clock = TestClock::manual();
    let f2 = Fixture::build(true, true, clock.clone(), 65_536);
    f2.remote
        .add_file("e1", "persist.bin", EntryCategory::Other, 1_000_000);
    let session2 = f2.login("synthetic-a").await;
    let id = f2
        .enqueue(&session2, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    f2.wait_state(&session2, &id, TransferState::Running).await;
    *f2.store.fail_next.lock().unwrap() =
        Some(mypikpak_core::transfers::ports::StorageError::Failed);
    for _ in 0..100 {
        clock.advance(1000);
        let snapshot = f2.service.snapshot(&session2).await.unwrap();
        if view_of(&snapshot, &id).state == TransferState::Failed {
            break;
        }
        tokio::task::yield_now().await;
    }
    let snapshot = f2.service.snapshot(&session2).await.unwrap();
    assert_eq!(view_of(&snapshot, &id).state, TransferState::Failed);
    assert_eq!(
        view_of(&snapshot, &id).error_code.as_deref(),
        Some("storage_failed")
    );
    f2.control(&session2, ControlAction::Retry, std::slice::from_ref(&id))
        .await
        .unwrap();
    for _ in 0..400 {
        clock.advance(1000);
        let snapshot = f2.service.snapshot(&session2).await.unwrap();
        if view_of(&snapshot, &id).state == TransferState::Completed {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(f2.store.task(&id).unwrap().state, TransferState::Completed);
}

#[tokio::test]
async fn midstream_network_failure_keeps_breakpoint_for_manual_retry() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "broken.bin", EntryCategory::Other, 200_000);
    *f.remote.midstream_fail_after.lock().unwrap() = Some(65_536);
    let session = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    let snapshot = f.wait_state(&session, &id, TransferState::Failed).await;
    assert_eq!(
        view_of(&snapshot, &id).error_code.as_deref(),
        Some("network_failed")
    );
    assert_eq!(view_of(&snapshot, &id).transferred_bytes, 65_536);
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.transferred_bytes, 65_536);
    assert!(stored.staging.is_some());
    f.control(&session, ControlAction::Retry, std::slice::from_ref(&id))
        .await
        .unwrap();
    f.wait_state(&session, &id, TransferState::Completed).await;
    let offsets: Vec<u64> = f
        .remote
        .open_log
        .lock()
        .unwrap()
        .iter()
        .map(|(_, offset)| *offset)
        .collect();
    assert_eq!(offsets, [0, 65_536]);
}
