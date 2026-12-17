#![allow(
    clippy::disallowed_methods,
    clippy::disallowed_macros,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]
//! TRF-D02 (audit #9): staging ownership is dropped only after the file is
//! gone; a failed deletion keeps the record and is retried at startup.

#[path = "transfer_common.rs"]
mod common;

use std::{sync::Arc, time::Duration};

use common::{Fixture, MemStore, view_of};
use mypikpak_core::transfers::{
    ControlAction, TransferService,
    ports::{SegmentCheckpoint, TransferStore},
};
use mypikpak_domain::{
    drive::EntryCategory,
    error::DomainError,
    transfers::{StagingFile, StagingState, TransferId, TransferState},
};

const WAIT: Duration = Duration::from_secs(20);
const ACCOUNT: &str = "synthetic-a";

/// A fresh service over the same durable store: the restart path.
fn restart(f: &Fixture) -> Arc<TransferService> {
    TransferService::new(
        f.capability.clone(),
        f.session.clone(),
        Some(f.remote.clone()),
        Some(f.store.clone() as Arc<dyn TransferStore>),
        Arc::new(f.fs.clone()),
        f.clock.clone(),
        0,
    )
}

async fn wait_until(label: &str, mut done: impl FnMut() -> bool) {
    let wait = async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(WAIT, wait)
        .await
        .unwrap_or_else(|_| panic!("condition never reached: {label}"));
}

fn pending(store: &MemStore) -> Vec<(TransferId, StagingFile)> {
    store.load_staging_cleanups().expect("cleanup query")
}

fn store_calls(store: &MemStore) -> Vec<&'static str> {
    store.calls.lock().unwrap().clone()
}

/// Enqueues a streaming download and pauses it once its first chunk landed, so
/// the task owns a staging file with real progress.
async fn paused_mid_chunk(f: &Fixture, session: &str, entry: &str, name: &str) -> TransferId {
    f.remote
        .add_file(entry, name, EntryCategory::Other, 200_000);
    f.remote
        .gate_after_bytes
        .store(65_536, std::sync::atomic::Ordering::Relaxed);
    let (entered, release) = f.remote.gate_first_chunk();
    let id = f
        .enqueue(session, "req-1", &[entry])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    tokio::time::timeout(WAIT, entered)
        .await
        .expect("the worker never reached its chunk gate")
        .ok();
    f.control(session, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    drop(release);
    f.wait_state(session, &id, TransferState::Paused).await;
    id
}

#[tokio::test]
async fn trf_d02_sharing_violation_keeps_staging_record_and_retries_on_startup() {
    let f = Fixture::new();
    f.remote
        .add_file("e1", "keep.bin", EntryCategory::Other, 200_000);
    let (entered, release) = f.remote.gate_first_chunk();
    let sid = f.login(ACCOUNT).await;
    let id = f
        .enqueue(&sid, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    tokio::time::timeout(WAIT, entered)
        .await
        .expect("the worker never reached its first chunk")
        .ok();
    f.control(&sid, ControlAction::Pause, std::slice::from_ref(&id))
        .await
        .unwrap();
    drop(release);
    f.wait_state(&sid, &id, TransferState::Paused).await;
    let staging = f
        .store
        .task(&id)
        .unwrap()
        .staging
        .clone()
        .expect("a paused download owns its staging file");
    assert_eq!(f.fs.staging_count(), 1);

    // A sharing violation: the file cannot be deleted right now.
    f.fs.fail_next("delete_owned_staging", DomainError::FileFailed);
    let removed = f
        .service
        .remove(&sid, vec![id.clone()], false)
        .await
        .unwrap();
    assert!(removed.failed_file_deletes.is_empty());
    assert!(
        removed
            .snapshot
            .tasks
            .iter()
            .all(|task| task.transfer_id != id),
        "the tombstone stays hidden from the snapshot"
    );
    let row = f.store.task(&id).expect("the tombstone row stays");
    assert_eq!(row.state, TransferState::Removed);
    let deferred = pending(&f.store);
    assert_eq!(deferred.len(), 1, "the cleanup is deferred, not dropped");
    assert_eq!(deferred[0].0, id);
    assert_eq!(deferred[0].1.path, staging.path);
    assert_eq!(deferred[0].1.owner, staging.owner);
    assert_eq!(f.fs.staging_count(), 1, "the file is still on disk");

    let service = restart(&f);
    let snapshot = service.snapshot(&sid).await.unwrap();
    assert!(
        snapshot.tasks.iter().all(|task| task.transfer_id != id),
        "a tombstone stays hidden after the restart"
    );
    assert_eq!(f.fs.staging_count(), 0, "startup retried the cleanup");
    assert!(pending(&f.store).is_empty());
    assert!(
        f.store.task(&id).unwrap().staging.is_none(),
        "ownership clears once the file is gone"
    );
}

#[tokio::test]
async fn trf_d02_completed_cleanup_failure_keeps_record() {
    let f = Fixture::new();
    // A cross-volume commit leaves the staging file behind for the cleanup.
    f.fs.set_cross_volume(true);
    f.remote
        .add_file("e1", "done.bin", EntryCategory::Other, 1_024);
    f.fs.fail_next("delete_owned_staging", DomainError::FileFailed);
    let sid = f.login(ACCOUNT).await;
    let id = f
        .enqueue(&sid, "req-1", &["e1"])
        .await
        .unwrap()
        .accepted_transfer_ids[0]
        .clone();
    f.wait_state(&sid, &id, TransferState::Completed).await;
    wait_until("the failed cleanup is recorded", || {
        !pending(&f.store).is_empty()
    })
    .await;

    let row = f.store.task(&id).unwrap();
    assert_eq!(row.state, TransferState::Completed);
    assert_eq!(row.staging_state, StagingState::Owned);
    assert!(
        row.staging.is_some(),
        "the record stays while the file is still there"
    );
    assert_eq!(
        view_of(&f.service.snapshot(&sid).await.unwrap(), &id).state,
        TransferState::Completed
    );
    assert_eq!(f.fs.staging_count(), 1);

    let service = restart(&f);
    service.snapshot(&sid).await.unwrap();
    assert_eq!(f.fs.staging_count(), 0, "startup retried the cleanup");
    assert!(f.store.task(&id).unwrap().staging.is_none());
    assert!(pending(&f.store).is_empty());
}

/// TRF-D02a: a stale breakpoint whose replacement file cannot be deleted keeps
/// the record and the deferred cleanup instead of being reset.
#[tokio::test]
async fn trf_d02a_ensure_staging_delete_failure_keeps_record_and_marks_pending() {
    let f = Fixture::new();
    let sid = f.login(ACCOUNT).await;
    let id = paused_mid_chunk(&f, &sid, "e1", "stale.bin").await;
    let before = f.store.task(&id).unwrap();
    let staging = before
        .staging
        .clone()
        .expect("a paused download owns staging");
    assert!(before.transferred_bytes > 0, "the first chunk landed");
    assert_eq!(f.fs.staging_count(), 1);

    // Stale breakpoint: the recorded segment checkpoints claim more than the
    // staging file holds, so starting the task replaces the breakpoint.
    f.store
        .save_segments(
            &id,
            &[SegmentCheckpoint {
                segment_index: 0,
                start_offset: 0,
                end_offset: 200_000,
                downloaded_bytes: 100_000,
            }],
        )
        .expect("segment fixture");
    // The replacement delete fails, so the owned file is still there.
    f.fs.fail_next("delete_owned_staging", DomainError::FileFailed);

    f.control(&sid, ControlAction::Resume, std::slice::from_ref(&id))
        .await
        .unwrap();
    let snapshot = f.wait_state(&sid, &id, TransferState::Failed).await;
    assert_eq!(
        view_of(&snapshot, &id).error_code.as_deref(),
        Some("storage_failed"),
        "the start is refused while the old file is still owned"
    );

    let calls = store_calls(&f.store);
    assert!(
        calls.contains(&"mark_staging_cleanup_pending"),
        "the cleanup is deferred, not forgotten"
    );
    assert!(
        !calls.contains(&"reset_progress"),
        "TRF-D02a: an un-deleted staging file never resets the breakpoint"
    );
    let row = f.store.task(&id).unwrap();
    let kept = row.staging.clone().expect("the record survives");
    assert_eq!(kept.path, staging.path);
    assert_eq!(kept.owner, staging.owner);
    assert_eq!(kept.identity, staging.identity);
    assert_eq!(row.staging_state, StagingState::Owned);
    assert_eq!(row.transferred_bytes, before.transferred_bytes);
    assert_eq!(
        f.store.load_segments(&id).expect("segments").len(),
        1,
        "the breakpoint rows survive the refused reset"
    );
    assert_eq!(f.fs.staging_count(), 1, "the file is still on disk");
    let deferred = pending(&f.store);
    assert_eq!(deferred.len(), 1);
    assert_eq!(deferred[0].0, id);
    assert_eq!(deferred[0].1.path, staging.path);
    assert_eq!(deferred[0].1.owner, staging.owner);

    // Startup recovery retries it by the recorded identity.
    let service = restart(&f);
    service.snapshot(&sid).await.unwrap();
    assert_eq!(f.fs.staging_count(), 0, "startup retried the cleanup");
    assert!(f.store.task(&id).unwrap().staging.is_none());
    assert!(pending(&f.store).is_empty());
}

/// TRF-D02a: a breakpoint reset whose file turned out not to be ours keeps the
/// record and the deferred cleanup instead of resetting the progress.
#[tokio::test]
async fn trf_d02a_reset_breakpoint_non_gone_keeps_record_and_marks_pending() {
    let f = Fixture::new();
    let sid = f.login(ACCOUNT).await;
    let id = paused_mid_chunk(&f, &sid, "e1", "range.bin").await;
    let before = f.store.task(&id).unwrap();
    let staging = before
        .staging
        .clone()
        .expect("a paused download owns staging");
    let landed = before.transferred_bytes;
    assert!(landed > 0);

    // Another writer took the path: the recorded owner no longer matches, so the
    // file stays on disk and is not ours to remove.
    f.fs.put_staging(
        &staging.path.0,
        "other-owner",
        landed,
        staging.identity.clone(),
    );
    // The provider answers with a shifted range, so the engine resets the
    // breakpoint after the resume.
    f.remote
        .wrong_start
        .store(true, std::sync::atomic::Ordering::Relaxed);
    f.control(&sid, ControlAction::Resume, std::slice::from_ref(&id))
        .await
        .unwrap();
    let snapshot = f.wait_state(&sid, &id, TransferState::Failed).await;
    assert_eq!(
        view_of(&snapshot, &id).error_code.as_deref(),
        Some("storage_failed"),
        "TRF-D02a: the reset is refused while the file is not gone"
    );

    let calls = store_calls(&f.store);
    assert!(calls.contains(&"mark_staging_cleanup_pending"));
    assert!(
        !calls.contains(&"reset_progress"),
        "TRF-D02a: a non-gone delete outcome never resets the breakpoint"
    );
    let row = f.store.task(&id).unwrap();
    let kept = row.staging.clone().expect("the record survives");
    assert_eq!(kept.path, staging.path);
    assert_eq!(kept.owner, staging.owner, "the recorded owner is preserved");
    assert_eq!(row.staging_state, StagingState::Owned);
    assert_eq!(row.transferred_bytes, landed);
    assert_eq!(f.fs.staging_count(), 1, "the foreign file is untouched");
    assert_eq!(f.fs.staging_bytes(&staging.path.0), Some(landed));
    let deferred = pending(&f.store);
    assert_eq!(deferred.len(), 1);
    assert_eq!(deferred[0].1.owner, staging.owner);

    // Startup recovery retries by the recorded identity and still finds the file
    // owned by someone else, so it defers again instead of orphaning data.
    let service = restart(&f);
    service.snapshot(&sid).await.unwrap();
    assert_eq!(f.fs.staging_count(), 1, "a foreign owner is never deleted");
    assert!(
        f.store.task(&id).unwrap().staging.is_some(),
        "the cleanup stays pending until the file is really gone"
    );
    assert_eq!(pending(&f.store).len(), 1);
}
