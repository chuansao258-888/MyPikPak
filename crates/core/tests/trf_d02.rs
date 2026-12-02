//! TRF-D02 (audit #9): staging ownership is dropped only after the file is
//! gone; a failed deletion keeps the record and is retried at startup.

#[path = "transfer_common.rs"]
mod common;

use std::{sync::Arc, time::Duration};

use common::{Fixture, MemStore, view_of};
use mypikpak_core::transfers::{ControlAction, TransferService, ports::TransferStore};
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
