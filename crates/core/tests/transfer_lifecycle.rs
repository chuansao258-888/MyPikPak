#[path = "transfer_common.rs"]
mod common;

use common::{Fixture, TestClock, drain_events, view_of};
use mypikpak_core::transfers::{
    ControlAction, TransferEvent, TransferUpdate, ports::TransferStore,
};
use mypikpak_domain::{drive::EntryCategory, error::DomainError, transfers::TransferState};

#[tokio::test]
async fn download_runs_to_completed_with_persisted_final_file_and_cleanup() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "海边日记.mp4", EntryCategory::Video, 200_000);
    let session = f.login("synthetic-a").await;
    let outcome = f.enqueue(&session, "req-1", &["e1"]).await.unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 1);
    assert!(outcome.partial_failures.is_empty());
    let id = outcome.accepted_transfer_ids[0].clone();
    let snapshot = f.wait_state(&session, &id, TransferState::Completed).await;
    let view = view_of(&snapshot, &id);
    assert_eq!(view.transferred_bytes, 200_000);
    assert_eq!(view.total_bytes, Some(200_000));
    assert!(view.can_delete_local_file);
    assert!(view.completed_at_ms.is_some());
    assert!(view.speed_bytes_per_sec.is_none());
    assert_eq!(view.destination_label, "下载");
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.state, TransferState::Completed);
    assert!(stored.staging.is_none());
    let final_path = stored.final_file.unwrap().path.0;
    assert_eq!(f.fs.final_entry(&final_path).unwrap().0, 200_000);
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(f.remote.open_count(), 1);
}

#[tokio::test]
async fn invalid_enqueue_inputs_have_zero_side_effects() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "file.bin", EntryCategory::Other, 1024);
    let session = f.login("synthetic-a").await;
    assert_eq!(
        f.enqueue("", "req-1", &["e1"]).await.err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        f.enqueue(&session, " ", &["e1"]).await.err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        f.enqueue(&session, "req-1", &[]).await.err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(
        f.enqueue(&session, "req-1", &[" "]).await.err(),
        Some(DomainError::InvalidInput)
    );
    assert_eq!(f.remote.resolve_count(), 0);
    assert_eq!(f.store.task_count(), 0);
}

#[tokio::test]
async fn scheduler_holds_three_active_and_starts_the_rest_in_fifo_order() {
    let clock = TestClock::manual();
    let f = Fixture::build(true, true, clock.clone(), 65_536);
    for index in 1..=5 {
        f.remote.add_file(
            &format!("e{index}"),
            &format!("f{index}.bin"),
            EntryCategory::Other,
            100_000,
        );
    }
    let session = f.login("synthetic-a").await;
    let outcome = f
        .enqueue(&session, "req-1", &["e1", "e2", "e3", "e4", "e5"])
        .await
        .unwrap();
    assert_eq!(outcome.accepted_transfer_ids.len(), 5);
    let snapshot = f
        .wait_for(&session, |snapshot| {
            snapshot
                .tasks
                .iter()
                .filter(|t| t.state == TransferState::Running)
                .count()
                == 3
                && snapshot
                    .tasks
                    .iter()
                    .filter(|t| t.state == TransferState::Queued)
                    .count()
                    == 2
        })
        .await;
    assert_eq!(f.service.queue_counts(), (2, 3));
    let opened: Vec<String> = f
        .remote
        .open_log
        .lock()
        .unwrap()
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    assert_eq!(opened, ["e1", "e2", "e3"]);
    let mut queued: Vec<&str> = snapshot
        .tasks
        .iter()
        .filter(|t| t.state == TransferState::Queued)
        .map(|t| t.source_entry_id.0.as_str())
        .collect();
    queued.sort_unstable();
    assert_eq!(queued, ["e4", "e5"]);
    for _ in 0..200 {
        clock.advance(500);
        let snapshot = f.service.snapshot(&session).await.unwrap();
        if snapshot
            .tasks
            .iter()
            .all(|t| t.state == TransferState::Completed)
        {
            break;
        }
        tokio::task::yield_now().await;
    }
    let snapshot = f.service.snapshot(&session).await.unwrap();
    assert!(
        snapshot
            .tasks
            .iter()
            .all(|t| t.state == TransferState::Completed)
    );
    let opened: Vec<String> = f
        .remote
        .open_log
        .lock()
        .unwrap()
        .iter()
        .map(|(id, _)| id.clone())
        .collect();
    assert_eq!(opened, ["e1", "e2", "e3", "e4", "e5"]);
    assert_eq!(f.service.queue_counts(), (0, 0));
}

#[tokio::test]
async fn pause_keeps_breakpoint_and_resume_continues_from_offset() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "resume.bin", EntryCategory::Other, 200_000);
    f.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);
    let (entered, release) = f.remote.gate_first_chunk();
    let session = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered.await.unwrap();
    let pausing = f
        .control(&session, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(pausing.skipped_count, 0);
    assert_eq!(
        view_of(&pausing.snapshot, &id).state,
        TransferState::Pausing
    );
    drop(release);
    let snapshot = f.wait_state(&session, &id, TransferState::Paused).await;
    assert_eq!(view_of(&snapshot, &id).transferred_bytes, 65_536);
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.state, TransferState::Paused);
    assert_eq!(stored.transferred_bytes, 65_536);
    let staging_path = stored.staging.unwrap().path.0;
    assert_eq!(f.fs.staging_bytes(&staging_path), Some(65_536));
    let outcome = f
        .control(&session, ControlAction::Resume, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(outcome.skipped_count, 0);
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
    let stored = f.store.task(&id).unwrap();
    assert_eq!(
        f.fs.final_entry(&stored.final_file.unwrap().path.0)
            .unwrap()
            .0,
        200_000
    );
}

#[tokio::test]
async fn cancel_running_removes_record_and_owned_staging() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "cancel.bin", EntryCategory::Other, 200_000);
    let (entered, release) = f.remote.gate_first_chunk();
    let session = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered.await.unwrap();
    let outcome = f
        .control(&session, ControlAction::Cancel, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(outcome.skipped_count, 0);
    drop(release);
    let snapshot = f
        .wait_for(&session, |snapshot| {
            snapshot.tasks.iter().all(|t| t.transfer_id != id)
        })
        .await;
    assert!(snapshot.tasks.is_empty());
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.state, TransferState::Removed);
    assert!(stored.staging.is_none());
    assert_eq!(f.fs.staging_count(), 0);
    assert_eq!(f.fs.file_count(), 0);
    assert!(
        f.store
            .find_request("synthetic-a", "req-1")
            .unwrap()
            .is_some()
    );
    let again = f
        .control(&session, ControlAction::Cancel, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(again.skipped_count, 1);
}

#[tokio::test]
async fn failed_download_retries_manually_and_pause_on_failed_is_skipped() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "retry.bin", EntryCategory::Other, 100_000);
    f.remote
        .open_fail_once
        .lock()
        .unwrap()
        .insert("e1".into(), DomainError::NetworkFailed);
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
    let skipped = f
        .control(&session, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    assert_eq!(skipped.skipped_count, 1);
    assert_eq!(view_of(&skipped.snapshot, &id).state, TransferState::Failed);
    f.control(&session, ControlAction::Retry, std::slice::from_ref(&id))
        .await
        .unwrap();
    f.wait_state(&session, &id, TransferState::Completed).await;
    assert_eq!(f.remote.open_count(), 2);
}

#[tokio::test]
async fn expired_link_refreshes_once_and_rate_limit_waits_for_manual_retry() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "expire.bin", EntryCategory::Other, 100_000);
    f.remote
        .expire_enabled
        .store(true, std::sync::atomic::Ordering::Relaxed);
    let session = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    f.wait_state(&session, &id, TransferState::Completed).await;
    assert_eq!(f.remote.resolve_count(), 3);
    assert_eq!(f.remote.open_count(), 2);

    let f2 = Fixture::new();
    f2.remote
        .add_file("e2", "limited.bin", EntryCategory::Other, 100_000);
    f2.remote
        .open_fail_once
        .lock()
        .unwrap()
        .insert("e2".into(), DomainError::RateLimited);
    let session2 = f2.login("synthetic-a").await;
    let id2 = f2
        .enqueue(&session2, "req-1", &["e2"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    let snapshot = f2.wait_state(&session2, &id2, TransferState::Failed).await;
    assert_eq!(
        view_of(&snapshot, &id2).error_code.as_deref(),
        Some("rate_limited")
    );
    assert_eq!(f2.remote.open_count(), 1);
    f2.control(&session2, ControlAction::Retry, std::slice::from_ref(&id2))
        .await
        .unwrap();
    f2.wait_state(&session2, &id2, TransferState::Completed)
        .await;
}

#[tokio::test]
async fn identity_change_at_zero_offset_is_adopted_but_midstream_mismatch_fails() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "adopt.bin", EntryCategory::Other, 100_000);
    let (entered, release) = f.remote.gate_first_chunk();
    let session = f.login("synthetic-a").await;
    let id = f
        .enqueue(&session, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered.await.unwrap();
    f.remote
        .identity_override
        .lock()
        .unwrap()
        .insert("e1".into(), "identity:e1:v2".into());
    f.control(&session, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    drop(release);
    f.wait_state(&session, &id, TransferState::Paused).await;
    f.control(&session, ControlAction::Resume, std::slice::from_ref(&id))
        .await
        .unwrap();
    f.wait_state(&session, &id, TransferState::Completed).await;
    assert_eq!(f.store.task(&id).unwrap().source_identity, "identity:e1:v2");

    let f2 = Fixture::new();
    f2.remote
        .add_file("e2", "mismatch.bin", EntryCategory::Other, 200_000);
    f2.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);
    let (entered2, release2) = f2.remote.gate_first_chunk();
    let session2 = f2.login("synthetic-a").await;
    let id2 = f2
        .enqueue(&session2, "req-1", &["e2"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    entered2.await.unwrap();
    f2.remote
        .identity_override
        .lock()
        .unwrap()
        .insert("e2".into(), "identity:e2:v2".into());
    f2.control(&session2, ControlAction::Pause, std::slice::from_ref(&id2))
        .await
        .unwrap();
    drop(release2);
    f2.wait_state(&session2, &id2, TransferState::Paused).await;
    f2.control(&session2, ControlAction::Resume, std::slice::from_ref(&id2))
        .await
        .unwrap();
    let snapshot = f2.wait_state(&session2, &id2, TransferState::Failed).await;
    assert_eq!(
        view_of(&snapshot, &id2).error_code.as_deref(),
        Some("transfer_source_mismatch")
    );
    assert_eq!(f2.store.task(&id2).unwrap().transferred_bytes, 0);
    f2.control(&session2, ControlAction::Retry, std::slice::from_ref(&id2))
        .await
        .unwrap();
    f2.wait_state(&session2, &id2, TransferState::Completed)
        .await;
    assert_eq!(f2.remote.open_log.lock().unwrap().last().unwrap().1, 0);
}

#[tokio::test]
async fn range_mismatch_restarts_from_zero_once_then_fails_without_splicing() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "range.bin", EntryCategory::Other, 100_000);
    f.remote
        .wrong_start
        .store(true, std::sync::atomic::Ordering::Relaxed);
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
        Some("transfer_source_mismatch")
    );
    assert_eq!(f.remote.open_count(), 2);
    let stored = f.store.task(&id).unwrap();
    assert_eq!(stored.transferred_bytes, 0);
    let staging = stored.staging.expect("failed task keeps its owned staging");
    assert_eq!(f.fs.staging_bytes(&staging.path.0), Some(0));
    assert_eq!(f.fs.staging_count(), 1);
}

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
